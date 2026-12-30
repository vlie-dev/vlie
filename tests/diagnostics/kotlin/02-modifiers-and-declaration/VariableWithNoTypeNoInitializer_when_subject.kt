// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
fun untyped(x: Int) {
    when (val y by lazy { x }) {
        //~^ K02026 delegated-when-subject
        //~^^ K22005
        else -> {}
    }
}
fun typed(x: Int) {
    when (val y: Int by lazy { x }) { //~ K22005
        else -> {}
    }
}
