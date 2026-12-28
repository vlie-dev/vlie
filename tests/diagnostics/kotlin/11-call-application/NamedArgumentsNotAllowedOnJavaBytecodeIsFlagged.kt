//! verdict: kotlinc 2.4.20 reject h=d1f058dc3d4d5f3d NO_VALUE_FOR_PARAMETER@9:9 NAMED_ARGUMENTS_NOT_ALLOWED@9:24 NAMED_PARAMETER_NOT_FOUND@9:24 NONE_APPLICABLE@14:8 NAMED_ARGUMENTS_NOT_ALLOWED@14:16 NAMED_PARAMETER_NOT_FOUND@14:16 NONE_APPLICABLE@15:20 NO_VALUE_FOR_PARAMETER@15:20 NAMED_ARGUMENTS_NOT_ALLOWED@15:24 NAMED_PARAMETER_NOT_FOUND@15:24 NO_VALUE_FOR_PARAMETER@16:8 NAMED_ARGUMENTS_NOT_ALLOWED@16:18 NAMED_PARAMETER_NOT_FOUND@16:18 NONE_APPLICABLE@17:5 NO_VALUE_FOR_PARAMETER@17:5 NO_VALUE_FOR_PARAMETER@17:5 NAMED_ARGUMENTS_NOT_ALLOWED@17:9 NAMED_PARAMETER_NOT_FOUND@17:9 NAMED_ARGUMENTS_NOT_ALLOWED@17:16 NAMED_PARAMETER_NOT_FOUND@17:16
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
