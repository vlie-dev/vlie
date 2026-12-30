//! expect: none
//! tests: K06004 companion-lateinit-getter
//! verdict: kotlinc 2.4.20 accept h=dfebda7533809f6c
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

class Session {
    fun start() {
        if (!isInitialized) {
            resource = Resource()
        }
    }

    fun active(): Boolean = isInitialized

    internal companion object {
        internal lateinit var resource: Resource
        internal val isInitialized get() = ::resource.isInitialized
    }
}

class Resource
