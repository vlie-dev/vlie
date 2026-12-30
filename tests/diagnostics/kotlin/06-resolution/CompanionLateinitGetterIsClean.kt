//! expect: none
//! tests: K06004 lateinit-is-initialized-boolean-type
//! from: cashapp/paparazzi/PaparazziSdk.kt:146,161
//! verdict: kotlinc 2.4.20 accept h=7abc4e30e7dba9f3
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Resource.kt =====
package resources

class Resource {
    fun prepare(): State = State()
}

class State
// ===== file: Session.kt =====
import resources.Resource
import resources.State

class Session {
    fun start() {
        if (!isInitialized) {
            resource = Resource()
        }
    }

    fun prepare() {
        if (!isInitialized) {
            resource = Resource()
            state = resource.prepare()
        }
    }

    fun active(): Boolean {
        val ready: Boolean = isInitialized
        return ready
    }

    internal companion object {
        internal lateinit var resource: Resource
        internal val isInitialized get() = ::resource.isInitialized
        internal lateinit var state: State

        internal fun directlyInitialized(): Boolean {
            val direct: Boolean = ::resource.isInitialized
            return direct
        }
    }
}
