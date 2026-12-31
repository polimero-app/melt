package app.polimero.melt

import java.io.File
import java.io.InputStream
import java.io.OutputStream

/**
 * Replaces a picked document's contents with `source`, so a failed export
 * never leaves a truncated file that looks complete. Opening the document
 * truncates it, so an existing document's contents are kept in `backup`
 * first and written back on failure; a new (empty) document is deleted.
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
    (readExisting() ?: error("document is unreadable")).use { input ->
      backup.outputStream().use { input.copyTo(it) }
    }
  }
  try {
    (open() ?: error("document is unwritable")).use { source.copyTo(it) }
  } catch (failure: Throwable) {
    runCatching {
      if (wasEmpty) delete()
      else (open() ?: error("document is unwritable")).use { output -> backup.inputStream().use { it.copyTo(output) } }
    }.onFailure { restore ->
      // Neither the export nor the old contents: remove the partial file.
      failure.addSuppressed(restore)
      runCatching(delete).onFailure(failure::addSuppressed)
    }
    throw failure
  } finally {
    backup.delete()
  }
}
