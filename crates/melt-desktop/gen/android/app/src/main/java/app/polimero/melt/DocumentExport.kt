package app.polimero.melt

import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.OutputStream

/**
 * Replaces a picked document's contents with `source`, so a failed export
 * never leaves a truncated file that looks complete. Opening the document
 * truncates it, so an existing document's contents are kept in `backup`
 * first and written back on failure; a new (empty) document is deleted.
 * Nothing is cleaned up if the document never opened, an existing document
 * is never deleted, and a backup that could not be restored is kept.
 */
fun replaceDocument(
  source: InputStream,
  wasEmpty: Boolean,
  readExisting: () -> InputStream?,
  open: () -> OutputStream?,
  delete: () -> Unit,
  backup: File,
) {
  if (!wasEmpty) {
    try {
      (readExisting() ?: error("document is unreadable")).use { input ->
        backup.outputStream().use { input.copyTo(it) }
      }
    } catch (failure: Throwable) {
      // An incomplete copy recovers nothing; the document is untouched.
      backup.delete()
      throw failure
    }
  }
  var truncated = false
  try {
    (open() ?: error("document is unwritable")).also { truncated = true }.use { source.copyTo(it) }
  } catch (failure: Throwable) {
    if (!truncated) {
      backup.delete()
      throw failure
    }
    if (wasEmpty) {
      runCatching(delete).onFailure(failure::addSuppressed)
    } else {
      runCatching {
        (open() ?: error("document is unwritable")).use { output -> backup.inputStream().use { it.copyTo(output) } }
      }.onSuccess { backup.delete() }.onFailure { restore ->
        failure.addSuppressed(restore)
        failure.addSuppressed(IOException("previous contents kept at ${backup.path}"))
      }
    }
    throw failure
  }
  backup.delete()
}
