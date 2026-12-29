//! verdict: kotlinc 2.4.20 reject h=e91196abd1536f93 UNSAFE_CALL@62:24
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: Assertions.java =====
public class Assertions {
    public static <T> void assertThat(T actual) {}

    public static void assertThat(String actual) {}

    public static void assertThat(CharSequence actual) {}

    public static void assertThat(int actual) {}

    public static void assertThat(boolean actual) {}
}

// ===== file: Probe.kt =====
import Assertions.assertThat
import java.lang.reflect.Type

interface Mapper {
    fun toText(value: Any, type: Type): String = ""
}

class Box

fun Box?.label(): String = "box"

class Probe {
    fun captureInAnonymousObject() {
        var captured: Type? = null
        val mapper = object : Mapper {
            override fun toText(value: Any, type: Type) = "".also { captured = type }
        }
        mapper.toText("a", String::class.java)
        assertThat(captured.toString())
        assertThat(captured.hashCode())
    }

    fun stringEquals(name: String?) {
        assertThat(name.equals("a"))
    }

    fun userExtension(box: Box?) {
        assertThat(box.label())
        assertThat(box.toString())
    }

    fun whenBranch(type: Type?, flag: Boolean) {
        when {
            flag -> assertThat(type.toString())
            else -> assertThat(type.hashCode())
        }
    }

    fun insideLambda(type: Type?) {
        run { assertThat(type.toString()) }
    }

    fun unsafeMember(type: Type?) {
        assertThat(type.typeName) //~ K12004 unsafe-member
    }
}
