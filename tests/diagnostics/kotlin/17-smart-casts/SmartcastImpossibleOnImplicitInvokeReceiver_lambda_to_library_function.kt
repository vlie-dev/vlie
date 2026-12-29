// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun call(start: (() -> Unit)?) {
    var callback = start
    kotlin.concurrent.thread { callback = null }
    if (callback != null) callback()
                       // ^^^^^^^^ K17006 lambda-to-library-function
}
