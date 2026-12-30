package app.polimero.melt

import android.security.keystore.KeyGenParameterSpec
import android.security.keystore.KeyProperties
import java.security.KeyStore
import javax.crypto.Cipher
import javax.crypto.KeyGenerator
import javax.crypto.SecretKey
import javax.crypto.spec.GCMParameterSpec

/**
 * Seals Melt's secrets (printer access codes, TLS pins, camera and plug
 * credentials) with an AES-256-GCM key that never leaves Android Keystore.
 * Rust stores only the sealed bytes; `aad` binds each one to its account.
 * Called only through JNI (see src/android.rs).
 */
object SecretBox {
  private const val ALIAS = "melt-secrets"
  private const val TRANSFORMATION = "AES/GCM/NoPadding"
  private const val IV_BYTES = 12

  @JvmStatic
  fun seal(aad: ByteArray, plaintext: ByteArray): ByteArray {
    val cipher = Cipher.getInstance(TRANSFORMATION)
    cipher.init(Cipher.ENCRYPT_MODE, key())
    cipher.updateAAD(aad)
    return cipher.iv + cipher.doFinal(plaintext)
  }

  @JvmStatic
  fun open(aad: ByteArray, sealed: ByteArray): ByteArray {
    require(sealed.size > IV_BYTES) { "sealed secret is truncated" }
    val cipher = Cipher.getInstance(TRANSFORMATION)
    cipher.init(Cipher.DECRYPT_MODE, key(), GCMParameterSpec(128, sealed, 0, IV_BYTES))
    cipher.updateAAD(aad)
    return cipher.doFinal(sealed, IV_BYTES, sealed.size - IV_BYTES)
  }

  @Synchronized
  private fun key(): SecretKey {
    val store = KeyStore.getInstance("AndroidKeyStore").apply { load(null) }
    (store.getKey(ALIAS, null) as SecretKey?)?.let { return it }
    val generator = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore")
    generator.init(
      KeyGenParameterSpec.Builder(ALIAS, KeyProperties.PURPOSE_ENCRYPT or KeyProperties.PURPOSE_DECRYPT)
        .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
        .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
        .setKeySize(256)
        .build()
    )
    return generator.generateKey()
  }
}
