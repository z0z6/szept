package org.komunikator.app

import android.app.Activity
import android.app.KeyguardManager
import android.view.MotionEvent
import android.widget.Toast
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.result.contract.ActivityResultContracts
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.text.selection.SelectionContainer
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.runtime.Composable
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInteropFilter
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.text.font.FontFamily
import androidx.compose.ui.unit.dp
import uniffi.komunikator_ffi.Contact
import uniffi.komunikator_ffi.ContactSecurity

/**
 * Ignores a tap that came through a window drawn over Szept by another app
 * (tapjacking): an overlay could show something harmless while the tap
 * confirms a pairing code or sends XNO. Android 12+ already blocks most
 * untrusted overlays; this covers older phones too.
 *
 * Put it on the buttons that commit something: "Kod się zgadza, dodaj",
 * "Wyślij … XNO".
 */
@OptIn(ExperimentalComposeUiApi::class)
@Composable
fun Modifier.refuseObscuredTouches(): Modifier {
    val context = LocalContext.current
    return this.pointerInteropFilter { event ->
        val obscured = event.flags and OBSCURED != 0
        if (obscured && event.actionMasked == MotionEvent.ACTION_DOWN) {
            Toast.makeText(context, t("Inna aplikacja zasłania ekran. Zamknij ją i spróbuj ponownie."), Toast.LENGTH_LONG).show()
        }
        // true = the event stops here and the button never sees the tap.
        obscured
    }
}

/** FLAG_WINDOW_IS_PARTIALLY_OBSCURED is 0x2 (Android 10+); older phones never set it. */
private const val OBSCURED = MotionEvent.FLAG_WINDOW_IS_OBSCURED or 0x2

/**
 * Asks for the phone's screen lock (PIN, pattern, password or fingerprint)
 * before an action, when the "wallet lock" setting is on and the phone has a
 * screen lock. Returns a function: `gate(description) { action }`. A
 * cancelled unlock runs nothing.
 */
@Composable
fun rememberScreenLockGate(): (String, () -> Unit) -> Unit {
    val context = LocalContext.current
    val pending = remember { mutableStateOf<(() -> Unit)?>(null) }
    val launcher = rememberLauncherForActivityResult(ActivityResultContracts.StartActivityForResult()) { result ->
        val action = pending.value
        pending.value = null
        if (result.resultCode == Activity.RESULT_OK) action?.invoke()
    }
    return remember(launcher) {
        { description: String, action: () -> Unit ->
            val keyguard = context.getSystemService(KeyguardManager::class.java)
            // Deprecated in favour of BiometricPrompt, which needs a new
            // dependency; this works the same on every Android version.
            @Suppress("DEPRECATION")
            val intent = if (Appearance.walletLock(context)) {
                keyguard?.createConfirmDeviceCredentialIntent(t("Potwierdź wysyłkę XNO"), description)
            } else {
                null
            }
            if (intent == null) {
                action()
            } else {
                pending.value = action
                launcher.launch(intent)
            }
        }
    }
}

private fun securityLevel(level: String): String = when (level) {
    "verified" -> t("Zweryfikowany: klucz postkwantowy (ML-DSA) sprawdzony numerem bezpieczeństwa.")
    "post_quantum" -> t("Klucz postkwantowy (ML-DSA) zapamiętany przy pierwszym połączeniu, jeszcze niesprawdzony.")
    else -> t("Tylko klucz klasyczny (Ed25519): kontakt ma starszą wersję Szeptu albo nie łączyliście się od aktualizacji.")
}

/** A contact's post-quantum key and the safety number to compare in person. */
@Composable
fun SecurityDialog(
    contact: Contact,
    security: ContactSecurity?,
    onVerify: (Boolean) -> Unit,
    onDismiss: () -> Unit,
) {
    AlertDialog(
        onDismissRequest = onDismiss,
        title = { Text(t("Bezpieczeństwo: {alias}", "alias" to contact.alias)) },
        text = {
            Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
                if (security == null) {
                    Text(t("Nie udało się odczytać danych bezpieczeństwa."))
                } else {
                    Text(securityLevel(security.level))
                    Text(
                        t("Porównaj ten numer z numerem na urządzeniu kontaktu – osobiście albo w rozmowie, w której słyszysz jego głos. Jeśli są takie same, nikt nie podsłuchuje i nie podszywa się pod żadne z was."),
                        style = MaterialTheme.typography.bodySmall,
                        color = MaterialTheme.colorScheme.onSurfaceVariant,
                    )
                    SelectionContainer {
                        Text(
                            security.safetyNumber,
                            fontFamily = FontFamily.Monospace,
                            style = MaterialTheme.typography.titleMedium,
                        )
                    }
                }
            }
        },
        confirmButton = {
            if (security != null && security.level != "classic") {
                val verified = security.level == "verified"
                TextButton(onClick = { onVerify(!verified) }) {
                    Text(if (verified) t("Cofnij weryfikację") else t("Numery się zgadzają"))
                }
            }
        },
        dismissButton = { TextButton(onClick = onDismiss) { Text(t("Zamknij")) } },
    )
}
