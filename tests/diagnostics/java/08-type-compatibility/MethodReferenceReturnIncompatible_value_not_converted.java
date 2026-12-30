//! tests: J08027 value-not-converted
//! tests: J08027 void-method-for-a-value
//! verdict: javac 27.0.1.1 reject h=b9350088a228e2b2 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.mref,-)@13:31 compiler.err.prob.found.req(compiler.misc.incompatible.ret.type.in.mref,-)@16:32
import java.util.function.Supplier;

class Targets {
    static String name() {
        return "n";
    }

    static void act() { }

    Supplier<Integer> count = Targets::name;
//~^ J08027 value-not-converted

    Supplier<String> nothing = Targets::act;
//~^ J08027 void-method-for-a-value
}
