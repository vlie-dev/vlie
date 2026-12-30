//! tests: K11006 inherited-java-bytecode
//! tests: K11006 receiver-java-bytecode-println
//! tests: K11006 receiver-java-bytecode-set-length
//! tests: K11006 static-import-java-bytecode-max
//! tests: K11006 static-java-bytecode-abs
//! verdict: kotlinc 2.4.20 reject h=d1f058dc3d4d5f3d NO_VALUE_FOR_PARAMETER@14:9 NAMED_ARGUMENTS_NOT_ALLOWED@14:24 NAMED_PARAMETER_NOT_FOUND@14:24 NONE_APPLICABLE@19:8 NAMED_ARGUMENTS_NOT_ALLOWED@19:16 NAMED_PARAMETER_NOT_FOUND@19:16 NONE_APPLICABLE@20:20 NO_VALUE_FOR_PARAMETER@20:20 NAMED_ARGUMENTS_NOT_ALLOWED@20:24 NAMED_PARAMETER_NOT_FOUND@20:24 NO_VALUE_FOR_PARAMETER@21:8 NAMED_ARGUMENTS_NOT_ALLOWED@21:18 NAMED_PARAMETER_NOT_FOUND@21:18 NONE_APPLICABLE@22:5 NO_VALUE_FOR_PARAMETER@22:5 NO_VALUE_FOR_PARAMETER@22:5 NAMED_ARGUMENTS_NOT_ALLOWED@22:9 NAMED_PARAMETER_NOT_FOUND@22:9 NAMED_ARGUMENTS_NOT_ALLOWED@22:16 NAMED_PARAMETER_NOT_FOUND@22:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

import java.lang.Math.max

class MyList : java.util.ArrayList<String>() {
    fun inherited() {
        ensureCapacity(minCapacity = 1) //~ K11006 inherited-java-bytecode
    }
}

fun direct(sb: StringBuilder, ps: java.io.PrintStream) {
    ps.println(x = "hi") //~ K11006 receiver-java-bytecode-println
    java.lang.Math.abs(a = 1) //~ K11006 static-java-bytecode-abs
    sb.setLength(newLength = 0) //~ K11006 receiver-java-bytecode-set-length
    max(a = 1, b = 2) //~ K11006 static-import-java-bytecode-max
}
