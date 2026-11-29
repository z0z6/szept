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
import android.os.SystemClock
import java.io.IOException
import java.security.SecureRandom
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
 * together meet in opposite roles within a second. Reading spells are kept
 * shorter than answering ones: two readers never meet, while two phones that
 * both answer still find each other through Android's own polling.
 *
 * This file only moves bytes. The keys, the checks and the state of the
 * exchange live in the Rust core (crates/core/src/pairing), which never hands
 * the identity key to Kotlin. A phone answers taps only while its pairing
 * window is open on an unlocked screen; at any other time the card service
 * answers like a phone without Szept.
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
     * Real attempts per opened window, like MAX_EXCHANGES for the card side in
     * crates/core/src/pairing/apdu.rs. Only a phone that answers as Szept
     * counts; a bank card in the phone case or any other tag does not.
     */
    private const val MAX_TAPS = 5

    /** Marks the foreground dispatch's own intents; see [onTagIntent]. */
    private const val EXTRA_TOKEN = "org.komunikator.app.NFC_TOKEN"

    private val main = Handler(Looper.getMainLooper())

    /** Only for the timing of the role switches; nothing secret comes from it. */
    private val timing = Random()
    private val secure = SecureRandom()

    /** The pairing window is open. */
    @Volatile private var wanted = false

    /** Taps are being taken: the window is open and the activity in front. */
    @Volatile private var running = false

    private var activity: Activity? = null
    private var adapter: NfcAdapter? = null
    private var emulate = false
    @Volatile private var messenger: Messenger? = null
    @Volatile private var card: NfcCard? = null
    private val readerOn = AtomicBoolean(false)

    /** Held while a tap is read or the role is being switched: never both. */
    private val reading = AtomicBoolean(false)
    @Volatile private var taps = 0

    /** A tag delivered while the activity was briefly paused for it. */
    private var pendingTag: Tag? = null

    /**
     * Unguessable, new for every opened window, carried only by the intents
     * Android's foreground dispatch makes for Szept. Another app can send
     * MainActivity an intent that looks like a tag (with a tag object of its
     * own making), but not with this token.
     */
    private var token: String? = null

    /** When the window opened, for its time limit; survives a recreated activity. */
    private var openedAt = 0L

    /** The fast mode saves a tap's contact once, however often the window is drawn. */
    private var saveClaimed = false

    /** How long the pairing window stays open without a tap. */
    const val WINDOW_MS = 120_000L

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
        saveClaimed = false
        openedAt = SystemClock.elapsedRealtime()
        token = ByteArray(16).also(secure::nextBytes).joinToString("") { "%02x".format(it) }
        _ui.value = Ui(Phase.WAITING)
        activity?.let(::begin)
    }

    /** The pairing window closed. */
    fun close() {
        wanted = false
        pendingTag = null
        token = null
        end()
        dropCard()
        _ui.value = Ui()
    }

    /** What is left of the window's time, counted from when it opened. */
    fun remainingMs(): Long = (WINDOW_MS - (SystemClock.elapsedRealtime() - openedAt)).coerceAtLeast(0)

    /** True the first time it is asked after a tap: the contact is saved once. */
    fun claimSave(): Boolean {
        if (saveClaimed) return false
        saveClaimed = true
        return true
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
        // Not from our dispatch: dropped without a word.
        val expected = token ?: return true
        if (intent.getStringExtra(EXTRA_TOKEN) != expected) return true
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
        // One card per opened window, so its limit of tries holds even when
        // the activity pauses and resumes (Android 9 and older do it for
        // every tag the foreground dispatch delivers).
        val windowCard = card ?: messenger.nfcCard()
        if (windowCard == null) {
            _ui.update { it.copy(phase = Phase.WAITING, note = t("Szept jeszcze się uruchamia. Spróbuj za chwilę.")) }
            return
        }
        this.messenger = messenger
        this.adapter = adapter
        emulate = activity.packageManager.hasSystemFeature(PackageManager.FEATURE_NFC_HOST_CARD_EMULATION)
        card = windowCard
        running = true
        _ui.update { it.copy(phase = Phase.WAITING, note = null) }
        if (emulate) {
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
            val mutable = if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
            val flags = PendingIntent.FLAG_UPDATE_CURRENT or mutable
            val intent = Intent(activity, activity.javaClass)
                .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)
                .putExtra(EXTRA_TOKEN, token)
            adapter.enableForegroundDispatch(activity, PendingIntent.getActivity(activity, 0, intent, flags), null, null)
        }
        // Start at once, in a random role.
        main.postDelayed(toggle, timing.nextInt(300).toLong())
        pendingTag?.let {
            pendingTag = null
            readInBackground(it)
        }
    }

    private fun end() {
        val wasRunning = running
        running = false
        main.removeCallbacks(toggle)
        if (!wasRunning) return
        val activity = activity ?: return
        val adapter = adapter ?: return
        if (readerOn.getAndSet(false)) runCatching { adapter.disableReaderMode(activity) }
        runCatching { adapter.disableForegroundDispatch(activity) }
        if (emulate) runCatching { CardEmulation.getInstance(adapter).unsetPreferredService(activity) }
    }

    /** The card holds a copy of the identity key: let it go now, not at the next garbage collection. */
    private fun dropCard() {
        card?.let { old ->
            card = null
            runCatching { old.close() }
        }
    }

    /** Switches between reading and answering, at random moments. */
    private val toggle = object : Runnable {
        override fun run() {
            if (!running) return
            val activity = activity ?: return
            val adapter = adapter ?: return
            if (!adapter.isEnabled) {
                // Switched off from the quick settings while the window was open.
                end()
                _ui.update { it.copy(phase = Phase.NFC_OFF) }
                return
            }
            // A tap being read keeps whatever mode it came in.
            if (reading.get()) {
                main.postDelayed(this, 300)
                return
            }
            val next = when {
                card?.busy() == true -> false
                // A phone that cannot answer like a card only reads.
                !emulate -> true
                else -> !readerOn.get()
            }
            switchReader(activity, adapter, next)
            // Reading spells short, answering ones longer (see the class).
            // Each switch restarts the NFC controller's search, so not faster.
            val delay = if (readerOn.get()) 300L + timing.nextInt(400) else 500L + timing.nextInt(500)
            main.postDelayed(this, delay)
        }
    }

    private fun switchReader(activity: Activity, adapter: NfcAdapter, on: Boolean) {
        if (readerOn.get() == on) return
        // Switching reading off would break a tap being read right now, so it
        // waits for the next tick; while it switches, a newly found tag is
        // left for the next spell rather than started and cut off.
        val guarded = !on
        if (guarded && !reading.compareAndSet(false, true)) return
        try {
            if (on) {
                val extras = Bundle().apply { putInt(NfcAdapter.EXTRA_READER_PRESENCE_CHECK_DELAY, 250) }
                adapter.enableReaderMode(activity, { tag -> read(tag) }, READER_FLAGS, extras)
            } else {
                adapter.disableReaderMode(activity)
            }
            readerOn.set(on)
        } catch (e: Exception) {
            // The adapter went away (NFC switched off): the next tick tries again.
        } finally {
            if (guarded) reading.set(false)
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
            isoDep.connect()
            isoDep.timeout = 3000
            val reader = messenger.nfcReader(isoDep.maxTransceiveLength) ?: return
            reader.use { _ ->
                var command = reader.firstCommand()
                var counted = false
                while (running) {
                    val step = reader.onResponse(isoDep.transceive(command))
                    if (!counted && reader.reachedPeer()) {
                        counted = true
                        if (++taps > MAX_TAPS) {
                            main.post(::tooManyTaps)
                            return
                        }
                    }
                    when (step) {
                        is NfcStep.Send -> command = step.command
                        is NfcStep.Paired -> {
                            main.post { paired(step.peer) }
                            return
                        }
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
        dropCard()
        _ui.value = Ui(Phase.STOPPED, note = t("Za dużo prób. Zamknij to okno i otwórz je jeszcze raz."))
    }

    private fun paired(peer: PairedPeer) {
        if (!running) return
        end()
        dropCard()
        _ui.value = Ui(Phase.PAIRED, peer = peer)
    }

    /** The core reports in English: say it in the person's language. */
    private fun explain(message: String): String = when {
        "not in pairing mode" in message ->
            t("Na drugim telefonie otwórz Dodaj kontakt i wybierz Przyłóż telefon (NFC).")
        "no Szept pairing" in message ->
            t("To nie był telefon z otwartym parowaniem Szeptu. Masz kartę zbliżeniową w etui? Wyjmij ją na chwilę.")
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
        if (!running) return NOT_HERE
        val card = card ?: return NOT_HERE
        val response = card.process(apdu)
        val peer = card.paired()
        when {
            peer != null -> main.post { paired(peer) }
            card.exhausted() -> main.post(::tooManyTaps)
        }
        return response
    }

    fun deactivated() {
        val card = card ?: return
        card.deactivated()
        // A reader that used up the tries without pairing: say so here too.
        if (card.paired() == null && card.exhausted()) main.post(::tooManyTaps)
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
