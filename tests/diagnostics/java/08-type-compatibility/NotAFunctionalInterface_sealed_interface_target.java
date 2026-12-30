//! tests: J08020 sealed-target
//! verdict: javac 27.0.1.1 reject h=a7063bdebc531c4c compiler.err.prob.found.req(compiler.misc.not.a.functional.intf,-)@14:20 compiler.err.prob.found.req(compiler.misc.not.a.functional.intf,-)@19:23
class Targets {
    sealed interface Shape permits Circle, Open {
        double area();
    }

    static final class Circle implements Shape {
        public double area() { return 1.0; }
    }

    non-sealed interface Open extends Shape { }

    Shape lambda = () -> 1.0;
//~^ J08020 sealed-target

    static double unit() { return 1.0; }

    Shape reference = Targets::unit;
//~^ J08020 sealed-target

    Open open = () -> 1.0;
}
