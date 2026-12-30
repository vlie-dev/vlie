//! tests: J08021 marker-interface
//! tests: J08021 default-overrides-the-abstract-method
//! verdict: javac 27.0.1.1 reject h=f6271631442287ae compiler.err.prob.found.req(compiler.misc.not.a.functional.intf.1,-)@11:21 compiler.err.prob.found.req(compiler.misc.not.a.functional.intf.1,-)@14:27
class Targets {
    interface Marker { }

    interface Defaulted extends Runnable {
        default void run() { }
    }

    Marker marker = () -> { };
//~^ J08021 marker-interface

    Defaulted defaulted = () -> { };
//~^ J08021 default-overrides-the-abstract-method
}
