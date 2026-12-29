//! tests: J08025 class-component
//! verdict: javac 27.0.1.1 reject h=78c1245fe818380b compiler.err.prob.found.req(compiler.misc.bad.intersection.target.for.functional.expr,-)@4:39
class Targets {
    Object task = (String & Runnable) () -> { };
//~^ J08025 class-component
}
