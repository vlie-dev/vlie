//! kotlin-module-name: flags
//! verdict: javac 25.0.5 reject h=182dd8c432137971 compiler.err.prob.found.req(compiler.misc.incompatible.arg.types.in.lambda,-)@48:13
// ===== file: Flags.kt =====
package repro

enum class TestCountry { AUSTRALIA, CANADA }

interface Flag {
    val country: TestCountry
}

class TestBooleanFlag(override val country: TestCountry) : Flag

class FakeFlags {
    fun <V : Any, F : Flag> overrideAny(
        clazz: Class<F>,
        value: V,
        matcher: (F) -> Boolean,
    ) {}

    fun <V : Any, F : Flag> overrideAny(
        clazz: Class<F>,
        value: V,
    ) {}

    fun <F : Flag> checkPair(
        clazz: Class<F>,
        matcher: (F, String) -> Boolean,
    ) {}
}
// ===== file: UseFlags.java =====
package repro;

public class UseFlags {
    void test(FakeFlags subject) {
        subject.<Boolean, TestBooleanFlag>overrideAny(
            TestBooleanFlag.class,
            true,
            (f) -> f.getCountry() == TestCountry.AUSTRALIA
        );
        subject.<TestBooleanFlag>checkPair(
            TestBooleanFlag.class,
            (f, tag) -> f.getCountry() == TestCountry.AUSTRALIA && !tag.isEmpty()
        );
        subject.<Boolean, TestBooleanFlag>overrideAny(
            TestBooleanFlag.class,
            true,
            (a, b) -> true //~ J08026
        );
    }
}
