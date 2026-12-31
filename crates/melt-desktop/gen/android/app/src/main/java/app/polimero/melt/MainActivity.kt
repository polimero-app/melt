package app.polimero.melt

import android.Manifest
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.DocumentsContract
import android.provider.OpenableColumns
import android.provider.Settings
import androidx.activity.enableEdgeToEdge
import java.io.File
import java.io.FileInputStream
import java.io.FileOutputStream
import java.lang.ref.WeakReference

/**
 * Reports to Rust (src/android.rs) whether Melt may use the local network:
 * visible (onStart/onStop) and holding ACCESS_LOCAL_NETWORK, which Android 17
 * requires for LAN access when targeting SDK 37. Network recovery restarts
 * printer sessions.
 */
class MainActivity : TauriActivity() {
  private var started = false
  /** The last default network seen; kept across stops so re-registering is quiet. */
  @Volatile private var network: Network? = null

  private val networkCallback = object : ConnectivityManager.NetworkCallback() {
    // Registering reports the current network at once: reconnect only when it
    // differs from the last one (a reconnected Wi-Fi is a new Network). The
    // first network after launch needs no restart: the session just began.
    override fun onAvailable(network: Network) {
      val previous = this@MainActivity.network
      this@MainActivity.network = network
      if (previous != null && previous != network) reportNetworkAvailable()
    }
  }

  override fun onCreate(savedInstanceState: Bundle?) {
    // Before super.onCreate starts Tauri and its network workers.
    initNative(applicationContext)
    current = WeakReference(this)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  override fun onStart() {
    super.onStart()
    started = true
    getSystemService(ConnectivityManager::class.java).registerDefaultNetworkCallback(networkCallback)
    report()
  }

  override fun onResume() {
    super.onResume()
    // The permission may have changed in system settings while away.
    report()
    if (permissionState() == UNKNOWN) requestPermissions(arrayOf(LOCAL_NETWORK), REQUEST_CODE)
  }

  override fun onStop() {
    started = false
    getSystemService(ConnectivityManager::class.java).unregisterNetworkCallback(networkCallback)
    report()
    super.onStop()
  }

  override fun onRequestPermissionsResult(requestCode: Int, permissions: Array<String>, grantResults: IntArray) {
    super.onRequestPermissionsResult(requestCode, permissions, grantResults)
    if (requestCode != REQUEST_CODE) return
    preferences().edit().putBoolean(ASKED, true).apply()
    report()
  }

  private fun report() = reportNetworkAccess(started, permissionState())

  private fun permissionState(): Int = when {
    Build.VERSION.SDK_INT < LOCAL_NETWORK_SDK -> GRANTED
    checkSelfPermission(LOCAL_NETWORK) == PackageManager.PERMISSION_GRANTED -> GRANTED
    preferences().getBoolean(ASKED, false) -> DENIED
    else -> UNKNOWN
  }

  private fun preferences() = getSharedPreferences("melt-permissions", Context.MODE_PRIVATE)

  private fun askAgain() {
    if (permissionState() == DENIED && !shouldShowRequestPermissionRationale(LOCAL_NETWORK)) {
      // Android no longer shows the prompt; the user has to allow it in settings.
      startActivity(
        Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, Uri.fromParts("package", packageName, null))
      )
    } else {
      requestPermissions(arrayOf(LOCAL_NETWORK), REQUEST_CODE)
    }
  }

  companion object {
    private const val LOCAL_NETWORK = "android.permission.ACCESS_LOCAL_NETWORK"
    private const val LOCAL_NETWORK_SDK = 37
    private const val REQUEST_CODE = 1
    private const val ASKED = "local-network-asked"
    private const val UNKNOWN = 0
    private const val GRANTED = 1
    private const val DENIED = 2
    private var current = WeakReference<MainActivity>(null)

    init {
      System.loadLibrary("melt_desktop")
    }

    @JvmStatic external fun initNative(context: Context)
    @JvmStatic external fun reportNetworkAccess(foreground: Boolean, permission: Int)
    @JvmStatic external fun reportNetworkAvailable()

    /** Called from Rust when the user asks to retry from the interface. */
    @JvmStatic
    fun requestLocalNetwork() {
      val activity = current.get() ?: return
      activity.runOnUiThread { activity.askAgain() }
    }

    /**
     * Copies a picked document into Melt's private staging file at `path` and
     * returns the provider's display name, which Rust treats as untrusted.
     */
    /** Only another app's content provider: never `file://` or Melt's own files. */
    private fun pickedDocument(uri: String): Uri {
      val document = Uri.parse(uri)
      val authority = document.encodedAuthority.orEmpty()
      // A `0@` user prefix or escapes would hide Melt's own provider from the check below.
      require(document.scheme == ContentResolver.SCHEME_CONTENT && Regex("[A-Za-z0-9._-]+").matches(authority)) { "not a picked document" }
      require(authority != BuildConfig.APPLICATION_ID && !authority.startsWith(BuildConfig.APPLICATION_ID + ".")) { "not a picked document" }
      return document
    }

    @JvmStatic
    fun importDocument(uri: String, path: String): String {
      val resolver = (current.get() ?: error("Melt is not running")).contentResolver
      val document = pickedDocument(uri)
      (resolver.openInputStream(document) ?: error("document is unreadable")).use { input ->
        FileOutputStream(path).use { output -> input.copyTo(output) }
      }
      val name = resolver.query(document, arrayOf(OpenableColumns.DISPLAY_NAME), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst()) cursor.getString(0) else null
      }
      return name ?: document.lastPathSegment ?: ""
    }

    /**
     * Writes a finished private file to the document the user picked,
     * replacing its contents. Cleanup of a failed export happens here: the
     * caller must not discard the document afterwards. If an existing
     * document could not be restored, its previous contents stay at `backup`.
     */
    @JvmStatic
    fun exportDocument(path: String, uri: String, backup: String) {
      val activity = current.get() ?: error("Melt is not running")
      val resolver = activity.contentResolver
      val document = pickedDocument(uri)
      // The save dialog gives a new, empty document unless the user picked an existing file.
      val wasEmpty = documentSize(resolver, document) == 0L
      FileInputStream(path).use { input ->
        replaceDocument(
          input,
          wasEmpty,
          { resolver.openInputStream(document) },
          { resolver.openOutputStream(document, "wt") },
          { DocumentsContract.deleteDocument(resolver, document) },
          File(backup),
        )
      }
    }

    private fun documentSize(resolver: ContentResolver, document: Uri): Long? =
      resolver.query(document, arrayOf(OpenableColumns.SIZE), null, null, null)?.use { cursor ->
        if (cursor.moveToFirst() && !cursor.isNull(0)) cursor.getLong(0) else null
      }

    /**
     * Deletes a picked document that never received its contents, so no empty
     * file is left behind. Anything with contents, or of unknown size, is the
     * user's and stays: the save dialog may have picked an existing file.
     */
    @JvmStatic
    fun discardDocument(uri: String) {
      val resolver = (current.get() ?: error("Melt is not running")).contentResolver
      val document = pickedDocument(uri)
      if (documentSize(resolver, document) == 0L) DocumentsContract.deleteDocument(resolver, document)
    }

    @JvmStatic
    fun openNotificationSettings() {
      val activity = current.get() ?: return
      activity.runOnUiThread {
        activity.startActivity(
          Intent(Settings.ACTION_APP_NOTIFICATION_SETTINGS).putExtra(Settings.EXTRA_APP_PACKAGE, activity.packageName)
        )
      }
    }

    /** Back with nothing left to close: background Melt as other apps do, rather than finishing it. */
    @JvmStatic
    fun leaveApp() {
      val activity = current.get() ?: return
      activity.runOnUiThread { activity.moveTaskToBack(true) }
    }
  }
}
