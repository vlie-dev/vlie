//! options: -opt-in=kotlin.contracts.ExperimentalContracts
//! tests: K12004 contract-shadowing
//! verdict: kotlinc 2.5.0 reject h=5297ccf484f8eca5 UNSAFE_CALL@86:16 UNSAFE_CALL@88:16 UNSAFE_CALL@90:16
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
import kotlin.contracts.*

class FakeEffect {
    infix fun implies(cond: Boolean) {}
}

class FakeBuilder {
    fun returns(): FakeEffect = FakeEffect()
}

class ShadowByMethod {
    fun contract(block: FakeBuilder.() -> Unit) {}
    fun check(x: Any?) {
        contract {
            returns() implies (x != null)
        }
    }
}

object ShadowByEnclosingObject {
    fun contract(block: FakeBuilder.() -> Unit) {}
    class Nested {
        fun check(x: Any?) {
            contract {
                returns() implies (x != null)
            }
        }
    }
}

class ShadowByCompanion {
    companion object {
        fun contract(block: FakeBuilder.() -> Unit) {}
    }
    fun check(x: Any?) {
        contract {
            returns() implies (x != null)
        }
    }
}

class NonShadowByStringProperty {
    val contract: String = ""
    fun check(x: Any?) {
        contract {
            returns() implies (x != null)
        }
        if (x == null) throw IllegalArgumentException()
    }
}

class NonShadowByZeroArgFun {
    fun contract() {}
    fun check(x: Any?) {
        contract {
            returns() implies (x != null)
        }
        if (x == null) throw IllegalArgumentException()
    }
}

class NonShadowByZeroArgClass {
    class contract()
    fun check(x: Any?) {
        contract {
            returns() implies (x != null)
        }
        if (x == null) throw IllegalArgumentException()
    }
}

fun testShadowed(
    a: ShadowByMethod,
    b: ShadowByEnclosingObject.Nested,
    c: ShadowByCompanion,
    s1: String?,
    s2: String?,
    s3: String?,
): Int {
    a.check(s1)
    val n1 = s1.length //~ K12004
    b.check(s2)
    val n2 = s2.length //~ K12004
    c.check(s3)
    val n3 = s3.length //~ K12004
    return n1 + n2 + n3
}

fun testNonShadowed(
    e: NonShadowByStringProperty,
    f: NonShadowByZeroArgFun,
    h: NonShadowByZeroArgClass,
    s1: String?,
    s2: String?,
    s3: String?,
): Int {
    e.check(s1)
    val n1 = s1.length
    f.check(s2)
    val n2 = s2.length
    h.check(s3)
    val n3 = s3.length
    return n1 + n2 + n3
}
