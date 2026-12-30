package app.polimero.melt

import android.Manifest
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.ConnectivityManager
import android.net.Network
import android.net.Uri
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.enableEdgeToEdge
import java.lang.ref.WeakReference

/**
 * Reports to Rust (src/android.rs) whether Melt may use the local network:
 * visible (onStart/onStop) and holding ACCESS_LOCAL_NETWORK, which Android 17
 * requires for LAN access when targeting SDK 37. Network recovery restarts
 * printer sessions.
 */
class MainActivity : TauriActivity() {
  private var started = false
  private val networkCallback = object : ConnectivityManager.NetworkCallback() {
    override fun onAvailable(network: Network) = reportNetworkAvailable()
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

    /** Back with nothing left to close: background Melt as other apps do, rather than finishing it. */
    @JvmStatic
    fun leaveApp() {
      val activity = current.get() ?: return
      activity.runOnUiThread { activity.moveTaskToBack(true) }
    }
  }
}
