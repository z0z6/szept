package org.komunikator.app

import android.app.Activity
import android.content.ContextWrapper
import android.content.Intent
import android.os.Build
import android.view.HapticFeedbackConstants
import android.widget.Toast
import android.provider.Settings
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.CircularProgressIndicator
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.OutlinedButton
import androidx.compose.material3.OutlinedTextField
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.DisposableEffect
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.platform.LocalView
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.delay
import uniffi.komunikator_ffi.PairedPeer

/**
 * The pairing window: while it is open, touching another phone with the same
 * window open exchanges identifiers. With code confirmation on (the default),
 * each person compares the code on both screens before the contact is saved;
 * with it off, the contact is saved on the tap and the window closes.
 */
@Composable
fun NfcPairingDialog(model: Messenger, appearance: Appearance, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val view = LocalView.current
    val ui by NfcPairing.ui.collectAsState()
    DisposableEffect(Unit) {
        NfcPairing.open()
        onDispose {
            // Turning the phone recreates the activity: the window and a code
            // on screen must survive that.
            if (context.findActivity()?.isChangingConfigurations != true) NfcPairing.close()
        }
    }
    // NFC switched on from the quick settings, or the core finished starting.
    LaunchedEffect(ui.phase, ui.note) {
        while (ui.phase == NfcPairing.Phase.NFC_OFF || ui.phase == NfcPairing.Phase.WAITING) {
            delay(1000)
            NfcPairing.retry()
        }
    }

    // A forgotten window stops answering taps and switching NFC modes.
    LaunchedEffect(ui.phase == NfcPairing.Phase.PAIRED) {
        if (ui.phase != NfcPairing.Phase.PAIRED) {
            // Counted from the opening, so turning the phone does not restart it.
            delay(NfcPairing.remainingMs())
            toast(context, t("Okno parowania NFC zamknęło się po 2 minutach."))
            onDismiss()
        }
    }

    val peer = ui.peer
    if (ui.phase == NfcPairing.Phase.PAIRED && peer != null) {
        LaunchedEffect(peer.id) { buzz(view) }
        if (appearance.nfcConfirm) {
            ConfirmPairingDialog(model, peer, onDismiss)
        } else {
            // The fast way: save at once under a free name and close.
            LaunchedEffect(peer.id) {
                // Drawn again after the phone turned: saved already.
                if (!NfcPairing.claimSave()) return@LaunchedEffect
                val existing = model.aliasOf(peer.id)
                if (existing != null) {
                    toast(context, t("{alias} jest już w Twoich kontaktach.", "alias" to existing))
                    onDismiss()
                } else {
                    model.addPairedContact(model.suggestAlias(peer.name), peer.id) { saved ->
                        toast(
                            context,
                            if (saved != null) t("Dodano kontakt {alias}.", "alias" to saved) else t("Nie udało się zapisać kontaktu."),
                        )
                        onDismiss()
                    }
                }
            }
        }
        return
    }

    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(t("Przyłóż telefon")) },
        text = {
            Column(
                verticalArrangement = Arrangement.spacedBy(12.dp),
                horizontalAlignment = Alignment.CenterHorizontally,
            ) {
                when (ui.phase) {
                    NfcPairing.Phase.NO_NFC -> Text(t("Ten telefon nie ma NFC. Dodaj kontakt kodem QR."))
                    NfcPairing.Phase.NFC_OFF -> {
                        Text(t("NFC jest wyłączone. Włącz je w ustawieniach i wróć tutaj."))
                        OutlinedButton(onClick = {
                            // Some phones have no NFC screen of their own.
                            runCatching { context.startActivity(Intent(Settings.ACTION_NFC_SETTINGS)) }
                                .recoverCatching { context.startActivity(Intent(Settings.ACTION_WIRELESS_SETTINGS)) }
                        }) { Text(t("Włącz NFC")) }
                    }
                    NfcPairing.Phase.STOPPED -> Unit
                    else -> {
                        Text(
                            t("Przyłóż tył telefonu do tyłu telefonu drugiej osoby i przytrzymaj chwilę. Ona też musi mieć otwarte to okno."),
                        )
                        CircularProgressIndicator(modifier = Modifier.size(32.dp))
                        Text(
                            t("Wymiana jest szyfrowana, a każdy telefon dowodzi, że to naprawdę jego identyfikator."),
                            style = MaterialTheme.typography.bodySmall,
                            color = MaterialTheme.colorScheme.onSurfaceVariant,
                        )
                    }
                }
                ui.note?.let {
                    Text(it, style = MaterialTheme.typography.bodySmall, color = MaterialTheme.colorScheme.error)
                }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text(t("Anuluj")) } },
    )
}

/** Shows the code both people compare, then saves the contact on "same code". */
@Composable
private fun ConfirmPairingDialog(model: Messenger, peer: PairedPeer, onDismiss: () -> Unit) {
    val context = LocalContext.current
    val state by model.state.collectAsState()
    val existing = remember(peer.id) { model.aliasOf(peer.id) }
    var alias by remember(peer.id) { mutableStateOf(model.suggestAlias(peer.name)) }
    val wanted = alias.trim()
    val oneWord = wanted.isNotEmpty() && wanted.none(Char::isWhitespace)
    val taken = state.contacts.any { it.alias == wanted }

    if (existing != null) {
        AlertDialog(
            onDismissRequest = onDismiss,
            title = { Text(t("Już się znacie")) },
            text = { Text(t("Ta osoba jest już w kontaktach jako {alias}.", "alias" to existing)) },
            confirmButton = { TextButton(onClick = onDismiss) { Text(t("OK")) } },
        )
        return
    }

    AlertDialog(
        // A stray tap outside must not count as either answer.
        onDismissRequest = {},
        title = { Text(t("Porównajcie kod")) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(12.dp)) {
                Text(t("Na obu telefonach musi być ten sam kod:"))
                Text(
                    peer.code,
                    style = MaterialTheme.typography.displaySmall,
                    fontFamily = FontFamily.Monospace,
                    fontWeight = FontWeight.SemiBold,
                    textAlign = TextAlign.Center,
                    modifier = Modifier
                        .fillMaxWidth()
                        .padding(vertical = 4.dp)
                        .semantics { contentDescription = peer.code.toCharArray().joinToString(" ") },
                )
                Text(
                    if (peer.name.isNotBlank()) {
                        t("Drugi telefon przedstawia się jako: {name}", "name" to peer.name)
                    } else {
                        t("Drugi telefon nie podał imienia.")
                    },
                )
                Text(
                    t("Jeśli kody się różnią, ktoś mógł się wtrącić w połączenie. Nie dodawaj wtedy kontaktu i spróbujcie jeszcze raz."),
                    style = MaterialTheme.typography.bodySmall,
                    color = MaterialTheme.colorScheme.onSurfaceVariant,
                )
                OutlinedTextField(
                    value = alias,
                    onValueChange = { alias = it },
                    label = { Text(t("Nazwa (jedno słowo)")) },
                    singleLine = true,
                    isError = wanted.isNotEmpty() && (!oneWord || taken),
                    supportingText = {
                        when {
                            wanted.isNotEmpty() && !oneWord -> Text(t("Nazwa musi być jednym słowem, bez spacji."))
                            taken -> Text(t("Masz już kontakt o tej nazwie."))
                        }
                    },
                )
            }
        },
        confirmButton = {
            TextButton(
                onClick = {
                    model.addPairedContact(wanted, peer.id) { saved ->
                        toast(
                            context,
                            if (saved != null) {
                                t("Dodano kontakt {alias}. Gdy druga osoba też potwierdzi kod, możecie pisać.", "alias" to saved)
                            } else {
                                t("Nie udało się zapisać kontaktu.")
                            },
                        )
                    }
                    onDismiss()
                },
                enabled = oneWord && !taken,
                modifier = Modifier.refuseObscuredTouches(),
            ) { Text(t("Kod się zgadza, dodaj")) }
        },
        dismissButton = {
            TextButton(onClick = onDismiss) { Text(t("Kod jest inny")) }
        },
    )
}

private tailrec fun android.content.Context.findActivity(): Activity? = when (this) {
    is Activity -> this
    is ContextWrapper -> baseContext.findActivity()
    else -> null
}

private fun toast(context: android.content.Context, text: String) =
    Toast.makeText(context.applicationContext, text, Toast.LENGTH_SHORT).show()

/** A short buzz when the phones found each other. */
private fun buzz(view: android.view.View) {
    view.performHapticFeedback(
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) HapticFeedbackConstants.CONFIRM else HapticFeedbackConstants.LONG_PRESS,
    )
}
