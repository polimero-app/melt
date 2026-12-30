package app.polimero.melt

import android.content.Context
import android.os.Bundle
import androidx.activity.enableEdgeToEdge

class MainActivity : TauriActivity() {
  override fun onCreate(savedInstanceState: Bundle?) {
    // Before super.onCreate starts Tauri and its network workers.
    initNative(applicationContext)
    enableEdgeToEdge()
    super.onCreate(savedInstanceState)
  }

  companion object {
    init {
      System.loadLibrary("melt_desktop")
    }

    @JvmStatic external fun initNative(context: Context)
  }
}
