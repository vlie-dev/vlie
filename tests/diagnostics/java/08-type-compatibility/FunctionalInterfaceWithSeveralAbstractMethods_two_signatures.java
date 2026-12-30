//! tests: J08022 two-signatures
//! tests: J08022 declared-beside-inherited
//! tests: J08022 intersection-of-two-functions
//! verdict: javac 27.0.1.1 reject h=82254ef98a83918b compiler.err.prob.found.req(compiler.misc.not.a.functional.intf.1,-)@17:29 compiler.err.prob.found.req(compiler.misc.not.a.functional.intf.1,-)@20:25 compiler.err.prob.found.req(compiler.misc.not.a.functional.intf.1,-)@23:49
import java.util.function.Consumer;

class Targets {
    interface Overloaded {
        void take(String s);
        void take(Integer i);
    }

    interface Extended extends Runnable {
        void stop();
    }

    Overloaded overloaded = x -> { };
//~^ J08022 two-signatures

    Extended extended = () -> { };
//~^ J08022 declared-beside-inherited

    Object both = (Runnable & Consumer<String>) () -> { };
//~^ J08022 intersection-of-two-functions
}
