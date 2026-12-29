//! verdict: javac 27.0.1.1 reject h=ff6d7733260b3545 compiler.err.bad.functional.intf.anno.1(compiler.misc.not.a.functional.intf.1,-)@2:1 compiler.err.bad.functional.intf.anno.1(compiler.misc.not.a.functional.intf.1,-)@6:1 compiler.err.bad.functional.intf.anno.1(compiler.misc.not.a.functional.intf,-)@14:1
@FunctionalInterface
//~^ J15011 interface-without-an-abstract-method
interface Empty {}

@FunctionalInterface
//~^ J15011 interface-with-two-abstract-methods
interface Two {
    void first();

    void second();
}

@FunctionalInterface
//~^ J15011 class-annotated-as-functional
class NotAnInterface {}
