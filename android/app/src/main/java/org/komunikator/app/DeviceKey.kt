package org.komunikator.app

import android.content.Context
import android.os.Build
import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.io.File
import java.security.KeyStore
import java.security.ProviderException
import java.security.SecureRandom
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * The device key: 32 random bytes that seal the identity key and the Nano
 * seed on disk (crates/core/src/sealed.rs).
 *
 * The key is stored only wrapped by an AES-256-GCM key that lives in Android
 * Keystore (in StrongBox when the phone has one) and never leaves it. A copy
 * of the app's files taken off the phone, from a backup or a forensic image,
 * cannot be opened anywhere else.
 *
 * The wrapping key needs no fingerprint or screen unlock: Szept receives
 * messages in the background, with the screen locked.
 */
object DeviceKey {
    private const val ALIAS = "szept-device-key-wrap"
    private const val FILE = "device.key.wrapped"
    private const val VERSION: Byte = 1
    private const val KEY_LEN = 32
    private const val IV_LEN = 12
    private const val TAG_BITS = 128
    private val AAD = "szept/device-key/v1".toByteArray()

    /** Returns the device key, creating it on first use. Clear the array after use. */
    @Synchronized
    fun get(context: Context): ByteArray {
        val file = File(context.noBackupFilesDir, FILE)
        val wrapper = wrappingKey()
        if (file.exists()) return unwrap(wrapper, file.readBytes())

        val key = ByteArray(KEY_LEN).also { SecureRandom().nextBytes(it) }
        val tmp = File(file.parentFile, "$FILE.tmp")
        tmp.writeBytes(wrap(wrapper, key))
        if (!tmp.renameTo(file)) {
            tmp.delete()
            key.fill(0)
            throw IllegalStateException("cannot store the device key")
        }
        return key
    }

    private fun wrappingKey(): SecretKey {
        val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
        (store.getKey(ALIAS, null) as? SecretKey)?.let { return it }
        return try {
            generate(strongBox = true)
        } catch (e: ProviderException) {
            // StrongBoxUnavailableException is a ProviderException: no secure element here.
            generate(strongBox = false)
        }
    }

    private fun generate(strongBox: Boolean): SecretKey {
        val spec = KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
            .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
            .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
            .setKeySize(256)
            .setRandomizedEncryptionRequired(true)
            .apply {
                if (strongBox && Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
                    setIsStrongBoxBacked(true)
                }
            }
            .build()
        return KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore").run {
            init(spec)
            generateKey()
        }
    }

    private fun wrap(wrapper: SecretKey, key: ByteArray): ByteArray {
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.ENCRYPT_MODE, wrapper)
        cipher.updateAAD(AAD)
        val sealed = cipher.doFinal(key)
        check(cipher.iv.size == IV_LEN) { "unexpected IV length" }
        return byteArrayOf(VERSION) + cipher.iv + sealed
    }

    private fun unwrap(wrapper: SecretKey, blob: ByteArray): ByteArray {
        require(blob.size == 1 + IV_LEN + KEY_LEN + TAG_BITS / 8 && blob[0] == VERSION) {
            "the device key file is damaged"
        }
        val cipher = Cipher.getInstance("AES/GCM/NoPadding")
        cipher.init(Cipher.DECRYPT_MODE, wrapper, GCMParameterSpec(TAG_BITS, blob, 1, IV_LEN))
        cipher.updateAAD(AAD)
        return cipher.doFinal(blob, 1 + IV_LEN, blob.size - 1 - IV_LEN)
    }
}
