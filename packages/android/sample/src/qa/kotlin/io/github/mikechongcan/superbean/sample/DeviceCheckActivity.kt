package io.github.mikechongcan.superbean.sample

import android.app.Activity
import android.os.Bundle
import android.util.Log
import android.widget.TextView
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.cancel
import kotlinx.coroutines.launch

class DeviceCheckActivity : Activity() {
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Main.immediate)
    @Volatile internal var visible = false
        private set

    override fun onCreate(state: Bundle?) {
        super.onCreate(state)
        val token = intent.getStringExtra("run") ?: return finish()
        setContentView(TextView(this).apply { text = "Checking ledger..." })
        scope.launch {
            try {
                DeviceChecks.run(this@DeviceCheckActivity)
                Log.i("BeanAndroid", "$token PASS")
            } catch (error: Throwable) {
                Log.e("BeanAndroid", "$token FAIL", error)
            } finally {
                finish()
            }
        }
    }

    override fun onResume() {
        super.onResume()
        visible = true
    }

    override fun onPause() {
        visible = false
        super.onPause()
    }

    override fun onDestroy() {
        scope.cancel()
        super.onDestroy()
    }
}
