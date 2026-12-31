package app.polimero.melt

import java.io.ByteArrayInputStream
import java.io.File
import java.io.IOException
import java.io.OutputStream
import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotNull
import org.junit.Assert.assertTrue
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Test

class DocumentExportTest {
  /** A document provider holding one document, whose next write can fail after `failAfter` bytes. */
  private class Provider(var contents: ByteArray?) {
    var failAfter: Int? = null
    var refuseOpens = 0 // the next opens fail before truncating anything
    fun open(): OutputStream {
      if (refuseOpens > 0) { refuseOpens--; throw IOException("provider refused") }
      val limit = failAfter.also { failAfter = null }
      contents = ByteArray(0) // "wt" truncates before anything is written
      return object : OutputStream() {
        override fun write(b: Int) {
          if (limit != null && contents!!.size >= limit) throw IOException("provider failed")
          contents = contents!! + b.toByte()
        }
      }
    }
    fun read() = contents?.let(::ByteArrayInputStream)
    fun delete() { contents = null }
  }

  private val source = ByteArray(64 * 1024) { it.toByte() }
  private val backup = File.createTempFile("export", ".backup").apply { delete() }

  private fun export(provider: Provider, wasEmpty: Boolean) =
    replaceDocument(ByteArrayInputStream(source), wasEmpty, provider::read, provider::open, provider::delete, backup)

  @Test
  fun aNewDocumentThatFailsPartwayIsRemoved() {
    val provider = Provider(ByteArray(0)).apply { failAfter = 1000 }
    assertThrows(IOException::class.java) { export(provider, wasEmpty = true) }
    assertNull(provider.contents)
  }

  @Test
  fun anExistingDocumentThatFailsPartwayGetsItsContentsBack() {
    val original = "the user's file".toByteArray()
    val provider = Provider(original).apply { failAfter = 1000 }
    assertThrows(IOException::class.java) { export(provider, wasEmpty = false) }
    assertArrayEquals(original, provider.contents)
    assertFalse(backup.exists())
  }

  @Test
  fun aDocumentThatCannotBeOpenedIsLeftAlone() {
    val original = "the user's file".toByteArray()
    val provider = Provider(original).apply { refuseOpens = 2 }
    assertThrows(IOException::class.java) { export(provider, wasEmpty = false) }
    assertArrayEquals(original, provider.contents)
    assertFalse(backup.exists())
  }

  @Test
  fun aFailedRestoreKeepsTheDocumentAndTheBackup() {
    val original = "the user's file".toByteArray()
    val provider = Provider(original).apply { failAfter = 1000 }
    val failure = assertThrows(IOException::class.java) {
      replaceDocument(ByteArrayInputStream(source), false, provider::read, {
        provider.open().also { provider.refuseOpens = 1 }
      }, provider::delete, backup)
    }
    assertNotNull("never deleted", provider.contents)
    assertArrayEquals(original, backup.readBytes())
    assertTrue(failure.suppressed.any { backup.path in it.message.orEmpty() })
    backup.delete()
  }

  @Test
  fun aBackupThatFailsPartwayIsRemovedAndTheDocumentLeftAlone() {
    val original = ByteArray(40_000) { 7 }
    val provider = Provider(original)
    val failingRead = {
      object : java.io.InputStream() {
        var read = 0
        override fun read(): Int {
          if (read == 20_000) throw IOException("provider failed")
          read++
          return 7
        }
      }
    }
    assertThrows(IOException::class.java) {
      replaceDocument(ByteArrayInputStream(source), false, failingRead, provider::open, provider::delete, backup)
    }
    assertArrayEquals(original, provider.contents)
    assertFalse("no partial backup left", backup.exists())
  }

  @Test
  fun aCompleteExportReplacesTheContents() {
    val provider = Provider("old".toByteArray())
    export(provider, wasEmpty = false)
    assertEquals(source.size, provider.contents!!.size)
    assertArrayEquals(source, provider.contents)
    assertFalse(backup.exists())
  }
}
