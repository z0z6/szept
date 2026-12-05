package org.komunikator.app

import android.view.MotionEvent
import android.widget.Toast
import androidx.compose.runtime.Composable
import androidx.compose.ui.ExperimentalComposeUiApi
import androidx.compose.ui.Modifier
import androidx.compose.ui.input.pointer.pointerInteropFilter
import androidx.compose.ui.platform.LocalContext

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
