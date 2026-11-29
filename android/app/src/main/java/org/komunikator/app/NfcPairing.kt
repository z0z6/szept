package org.komunikator.app

import android.app.Activity
import android.app.PendingIntent
import android.content.ComponentName
import android.content.Intent
import android.content.pm.PackageManager
import android.nfc.NfcAdapter
import android.nfc.Tag
import android.nfc.cardemulation.CardEmulation
import android.nfc.cardemulation.HostApduService
import android.nfc.tech.IsoDep
import android.os.Build
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import java.io.IOException
import java.util.Random
import java.util.concurrent.atomic.AtomicBoolean
import kotlin.concurrent.thread
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.asStateFlow
import kotlinx.coroutines.flow.update
import uniffi.komunikator_ffi.NfcCard
import uniffi.komunikator_ffi.NfcStep
import uniffi.komunikator_ffi.PairedPeer

/**
 * Pairing by touching two phones over NFC.
 *
 * Android has no phone-to-phone NFC any more, so one phone answers like a
 * contactless card ([PairingApduService]) while the other reads it. Nobody
 * has to choose: while the pairing window is open, each phone switches
 * between reading and answering at random moments, so two phones held
 * together meet in opposite roles within a second.
 *
 * This file only moves bytes. The keys, the checks and the state of the
 * exchange live in the Rust core (crates/core/src/pairing), which never hands
 * the identity key to Kotlin. A phone answers taps only while its pairing
 * window is open on an unlocked screen; at any other time the card service
 * refuses every command.
 */
object NfcPairing {
    enum class Phase { CLOSED, NO_NFC, NFC_OFF, WAITING, STOPPED, PAIRED }

    data class Ui(
        val phase: Phase = Phase.CLOSED,
        /** What went wrong with the last tap, if anything. */
        val note: String? = null,
        val peer: PairedPeer? = null,
    )

    private val _ui = MutableStateFlow(Ui())
    val ui: StateFlow<Ui> = _ui.asStateFlow()

    /**
     * The answer while the pairing window is closed: "no such application",
     * exactly what Android itself says when no app has the identifier. A
     * reader held to the phone cannot even tell that Szept is installed.
     */
    private val NOT_HERE = byteArrayOf(0x6A, 0x82.toByte())

    // No system beep: switching roles would make it sound at every attempt.
    private val READER_FLAGS = NfcAdapter.FLAG_READER_NFC_A or NfcAdapter.FLAG_READER_NFC_B or
        NfcAdapter.FLAG_READER_SKIP_NDEF_CHECK or NfcAdapter.FLAG_READER_NO_PLATFORM_SOUNDS

    /**
     * Taps read per opened window, like MAX_EXCHANGES for the card side in
     * crates/core/src/pairing/apdu.rs. Someone in the middle who keeps
     * restarting the exchange, hoping the codes match by chance, gets only
     * this many one-in-a-million tries.
     */
    private const val MAX_TAPS = 5

    private val main = Handler(Looper.getMainLooper())

    /** Only for the timing of the role switches; nothing secret comes from it. */
    private val timing = Random()

    /** The pairing window is open. */
    @Volatile private var wanted = false

    /** Taps are being taken: the window is open and the activity in front. */
    @Volatile private var running = false

    private var activity: Activity? = null
    @Volatile private var messenger: Messenger? = null
    @Volatile private var card: NfcCard? = null
    private val readerOn = AtomicBoolean(false)
    private val reading = AtomicBoolean(false)
    @Volatile private var taps = 0

    /** A tag delivered while the activity was briefly paused for it. */
    private var pendingTag: Tag? = null

    /** The pairing window opened. */
    fun open() {
        // Still open from before the activity was recreated (the phone
        // turned): keep the code and the count of taps.
        if (wanted) {
            retry()
            return
        }
        wanted = true
        taps = 0
        _ui.value = Ui(Phase.WAITING)
        activity?.let(::begin)
    }

    /** The pairing window closed. */
    fun close() {
        wanted = false
        pendingTag = null
        end()
        _ui.value = Ui()
    }

    fun resumed(activity: Activity) {
        this.activity = activity
        val phase = _ui.value.phase
        if (wanted && phase != Phase.PAIRED && phase != Phase.STOPPED) begin(activity)
    }

    /** Must run before the activity's own onPause returns. */
    fun paused(activity: Activity) {
        end()
        if (this.activity === activity) this.activity = null
    }

    /** A tag the foreground dispatch delivered: maybe the other phone. */
    fun onTagIntent(intent: Intent): Boolean {
        val action = intent.action
        if (action != NfcAdapter.ACTION_TAG_DISCOVERED &&
            action != NfcAdapter.ACTION_TECH_DISCOVERED &&
            action != NfcAdapter.ACTION_NDEF_DISCOVERED
        ) {
            return false
        }
        val tag = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            intent.getParcelableExtra(NfcAdapter.EXTRA_TAG, Tag::class.java)
        } else {
            @Suppress("DEPRECATION")
            intent.getParcelableExtra<Tag>(NfcAdapter.EXTRA_TAG)
        }
        if (tag == null || !wanted) return true
        // Android 9 and older pause the activity to deliver the intent, which
        // ended the pairing for a moment: the tag waits for resumed().
        if (!running) {
            pendingTag = tag
            return true
        }
        readInBackground(tag)
        return true
    }

    /** Tries again, when NFC was off or the core was still starting. */
    fun retry() {
        val phase = _ui.value.phase
        if (wanted && !running && phase != Phase.PAIRED && phase != Phase.STOPPED) activity?.let(::begin)
    }

    /** Claims the reading role here, so no role switch can slip in before the thread runs. */
    private fun readInBackground(tag: Tag) {
        if (!reading.compareAndSet(false, true)) return
        thread(name = "szept-nfc") { readClaimed(tag) }
    }

    private fun canEmulate(activity: Activity) =
        activity.packageManager.hasSystemFeature(PackageManager.FEATURE_NFC_HOST_CARD_EMULATION)

    private fun begin(activity: Activity) {
        if (running) return
        val adapter = NfcAdapter.getDefaultAdapter(activity)
        if (adapter == null) {
            _ui.update { it.copy(phase = Phase.NO_NFC) }
            return
        }
        if (!adapter.isEnabled) {
            _ui.update { it.copy(phase = Phase.NFC_OFF) }
            return
        }
        val messenger = (activity.application as SzeptApp).messenger
        val newCard = messenger.nfcCard()
        if (newCard == null) {
            _ui.update { it.copy(phase = Phase.WAITING, note = t("Szept jeszcze się uruchamia. Spróbuj za chwilę.")) }
            return
        }
        this.messenger = messenger
        card = newCard
        running = true
        _ui.update { it.copy(phase = Phase.WAITING, note = null) }
        if (canEmulate(activity)) {
            // Should another app claim the same identifier, Szept still wins
            // while its window is in front.
            runCatching {
                CardEmulation.getInstance(adapter)
                    .setPreferredService(activity, ComponentName(activity, PairingApduService::class.java))
            }
        }
        // Between reading spells Android polls for tags itself. The other
        // phone found that way comes to Szept instead of a system chooser.
        runCatching {
            val flags = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
            val intent = Intent(activity, activity.javaClass).addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
            adapter.enableForegroundDispatch(activity, PendingIntent.getActivity(activity, 0, intent, flags), null, null)
        }
        main.post(toggle)
        pendingTag?.let {
            pendingTag = null
            readInBackground(it)
        }
    }

    private fun end() {
        val wasRunning = running
        running = false
        card = null
        main.removeCallbacks(toggle)
        if (!wasRunning) return
        val activity = activity ?: return
        val adapter = NfcAdapter.getDefaultAdapter(activity) ?: return
        if (readerOn.getAndSet(false)) runCatching { adapter.disableReaderMode(activity) }
        runCatching { adapter.disableForegroundDispatch(activity) }
        if (canEmulate(activity)) runCatching { CardEmulation.getInstance(adapter).unsetPreferredService(activity) }
    }

    /** Switches between reading and answering, at random moments. */
    private val toggle = object : Runnable {
        override fun run() {
            if (!running) return
            val activity = activity ?: return
            val adapter = NfcAdapter.getDefaultAdapter(activity) ?: return
            when {
                // A tap is under way: changing modes now would break it.
                reading.get() -> Unit
                card?.busy() == true -> setReader(activity, adapter, false)
                // A phone that cannot answer like a card only reads.
                !canEmulate(activity) -> setReader(activity, adapter, true)
                else -> setReader(activity, adapter, !readerOn.get())
            }
            // Each switch restarts the NFC controller's search, so not too often.
            main.postDelayed(this, 500L + timing.nextInt(700))
        }
    }

    private fun setReader(activity: Activity, adapter: NfcAdapter, on: Boolean) {
        if (readerOn.get() == on) return
        runCatching {
            if (on) {
                val extras = Bundle().apply { putInt(NfcAdapter.EXTRA_READER_PRESENCE_CHECK_DELAY, 250) }
                adapter.enableReaderMode(activity, { tag -> read(tag) }, READER_FLAGS, extras)
            } else {
                adapter.disableReaderMode(activity)
            }
            readerOn.set(on)
        }
    }

    /** Reads the other phone, on reader mode's own thread. */
    private fun read(tag: Tag) {
        if (!running || !reading.compareAndSet(false, true)) return
        readClaimed(tag)
    }

    /** Reads the other phone, once the reading role is ours. May take a moment. */
    private fun readClaimed(tag: Tag) {
        val isoDep = IsoDep.get(tag)
        val messenger = messenger
        if (isoDep == null || messenger == null || !running) {
            reading.set(false)
            return
        }
        try {
            if (++taps > MAX_TAPS) {
                main.post(::tooManyTaps)
                return
            }
            isoDep.connect()
            isoDep.timeout = 3000
            val reader = messenger.nfcReader(isoDep.maxTransceiveLength) ?: return
            var command = reader.firstCommand()
            while (running) {
                when (val step = reader.onResponse(isoDep.transceive(command))) {
                    is NfcStep.Send -> command = step.command
                    is NfcStep.Paired -> {
                        main.post { paired(step.peer) }
                        return
                    }
                }
            }
        } catch (e: IOException) {
            // Most often the phones moved apart too early.
            note(t("Przytrzymaj telefony razem trochę dłużej, aż pojawi się kod."))
        } catch (e: Exception) {
            note(explain(e.message ?: ""))
        } finally {
            runCatching { isoDep.close() }
            reading.set(false)
        }
    }

    private fun note(text: String) = main.post {
        if (running) _ui.update { it.copy(note = text) }
    }

    private fun tooManyTaps() {
        if (!running) return
        end()
        _ui.value = Ui(Phase.STOPPED, note = t("Za dużo prób. Zamknij to okno i otwórz je jeszcze raz."))
    }

    private fun paired(peer: PairedPeer) {
        if (!running) return
        end()
        _ui.value = Ui(Phase.PAIRED, peer = peer)
    }

    /** The core reports in English: say it in the person's language. */
    private fun explain(message: String): String = when {
        "not in pairing mode" in message ->
            t("Na drugim telefonie otwórz Dodaj kontakt i wybierz Przyłóż telefon (NFC).")
        "no Szept pairing" in message ->
            t("To nie jest telefon z otwartym parowaniem Szeptu.")
        "different version" in message ->
            t("Drugi telefon ma inną wersję Szeptu. Zaktualizujcie aplikację na obu.")
        "your own identifier" in message ->
            t("To Twój własny identyfikator.")
        "took too long" in message ->
            t("Przytrzymaj telefony razem trochę dłużej, aż pojawi się kod.")
        "too limited" in message ->
            t("Ten telefon nie obsługuje takiego połączenia NFC. Dodaj kontakt kodem QR.")
        else ->
            t("Parowanie się nie udało: dane z drugiego telefonu nie przeszły kontroli. Spróbujcie jeszcze raz.")
    }

    // The card side, called by PairingApduService on the main thread.

    fun processApdu(apdu: ByteArray): ByteArray {
        val card = card ?: return NOT_HERE
        val response = card.process(apdu)
        card.paired()?.let { peer -> main.post { paired(peer) } }
        return response
    }

    fun deactivated() {
        card?.deactivated()
    }
}

/**
 * Lets another phone read this one like a contactless card. Android routes
 * only commands for Szept's own identifier here (res/xml/apduservice.xml),
 * and only while the screen is unlocked.
 */
class PairingApduService : HostApduService() {
    override fun processCommandApdu(commandApdu: ByteArray, extras: Bundle?): ByteArray =
        NfcPairing.processApdu(commandApdu)

    override fun onDeactivated(reason: Int) = NfcPairing.deactivated()
}
