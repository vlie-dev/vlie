//! expect: none
//! verdict: kotlinc 2.5.0 accept h=77e30b4b324d2471 RETURN_VALUE_NOT_USED@43:5 RETURN_VALUE_NOT_USED@52:9 RETURN_VALUE_NOT_USED@55:9 RETURN_VALUE_NOT_USED@61:27 RETURN_VALUE_NOT_USED@66:27 RETURN_VALUE_NOT_USED@70:27 RETURN_VALUE_NOT_USED@71:28
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: callbacks/Callbacks.kt =====
package callbacks

class Hook(val number: Int)

fun Hook(action: java.util.TimerTask.() -> Unit) {}
fun configure(action: java.util.TimerTask.() -> Unit) {}

class Factory(val action: java.util.TimerTask.() -> Unit)
fun Factory(number: Int) {}

class CompanionFactory(val number: Int) {
    companion object {
        operator fun invoke(action: java.util.TimerTask.() -> Unit) {}
    }
}
fun CompanionFactory(number: String) {}

object ObjectFactory {
    operator fun invoke(action: java.util.TimerTask.() -> Unit) {}
    operator fun invoke(number: Int, action: java.util.TimerTask.() -> Unit) {}
}
fun ObjectFactory(number: String) {}
fun ObjectFactory(number: String, action: String.() -> Unit) {}

fun interface TaskAction {
    fun run(task: java.util.TimerTask)
}
fun TaskAction(number: String) {}

// ===== file: app/RepeatedTask.kt =====
package app

import kotlin.concurrent.timer
import kotlin.concurrent.fixedRateTimer

fun start() {
    timer(name = "t", daemon = true, initialDelay = 1L, period = 1L) {
        this.cancel()
    }
}

class RepeatedTask {
    var timer: java.util.Timer? = null

    fun start() {
        timer(name = "t", daemon = true, initialDelay = 1L, period = 1L) {
            this.cancel()
        }
        fixedRateTimer(name = "t", daemon = true, initialDelay = 1L, period = 1L) {
            this@fixedRateTimer.cancel()
            cancel()
        }
    }
    fun qualified() {
        kotlin.concurrent.timer(name = "t", daemon = true, initialDelay = 1L, period = 1L) {
            this.cancel()
            this@timer.cancel()
            cancel()
        }
        kotlin.concurrent.fixedRateTimer(name = "t", daemon = true, initialDelay = 1L, period = 1L) {
            this@fixedRateTimer.cancel()
            cancel()
        }
        kotlin.concurrent.timerTask { this.cancel() }
        kotlin.collections.buildList { add("x") }
        val configure: Any.(String.() -> Unit) -> Unit = {}
        callbacks.configure { this.cancel() }
        callbacks.Hook { this.cancel() }
        callbacks.Hook(1)
        callbacks.Factory { this.cancel() }
        callbacks.Factory(1)
        callbacks.CompanionFactory { this.cancel() }
        callbacks.ObjectFactory { this.cancel() }
        callbacks.ObjectFactory(1) { this.cancel() }
        val action: callbacks.TaskAction = callbacks.TaskAction { it.cancel() }
    }
}
