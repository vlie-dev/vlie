//! tests: J15011 local-empty
//! tests: J15011 local-several
//! tests: J15011 local-class
//! verdict: javac 27.0.1.1 reject h=4aee1e41d1bc723d compiler.err.bad.functional.intf.anno.1(compiler.misc.not.a.functional.intf.1,-)@7:9 compiler.err.bad.functional.intf.anno.1(compiler.misc.not.a.functional.intf.1,-)@10:9 compiler.err.bad.functional.intf.anno.1(compiler.misc.not.a.functional.intf,-)@12:9
class Host {
    void f() {
        @FunctionalInterface interface Empty {}
//~^ J15011 local-empty
        @FunctionalInterface interface Good { void run(); }
        @FunctionalInterface interface Several { void run(); void stop(); }
//~^ J15011 local-several
        @FunctionalInterface class Ordinary {}
//~^ J15011 local-class
        interface Parent { void run(); }
        @FunctionalInterface interface Child extends Parent { boolean equals(Object other); }
    }
}
