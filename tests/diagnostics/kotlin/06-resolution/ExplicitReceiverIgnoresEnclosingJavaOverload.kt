//! expect: none
//! verdict: kotlinc 2.5.0 accept h=f55b9b5eea00c8af
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import java.io.ByteArrayOutputStream

fun String.write(value: Int): String = this + value

class Sink : ByteArrayOutputStream() {
    fun use(input: String) {
        val result: String = input.write(1)
        val ordinary: Unit = write(1)
    }
}
