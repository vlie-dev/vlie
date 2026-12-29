//! tests: J08020 class-target
//! verdict: javac 27.0.1.1 reject h=07aff515ec93ca72 compiler.err.prob.found.req(compiler.misc.not.a.functional.intf,-)@8:19 compiler.err.prob.found.req(compiler.misc.not.a.functional.intf,-)@13:22
class Targets {
    abstract static class Task {
        abstract void run();
    }

    Task lambda = () -> { };
//~^ J08020 class-target

    static void stop() { }

    Task reference = Targets::stop;
//~^ J08020 class-target
}
