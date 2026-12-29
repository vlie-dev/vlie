//! tests: J11003 verbose-diags-at-the-invocation
//! options: -Xdiags:verbose
//! verdict: javac 27.0.1.1 reject h=6e04a35969be532b compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@10:9 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@12:9 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.method)@14:9 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.method)@16:15
class Target {
    Target(Integer x) {}

    static void take(Integer x) {}

    void run() {
        new Target("");
        //~^ J11003 verbose-diags-at-the-invocation
        new Target("") {};
        //~^ J11003 verbose-diags-at-the-invocation
        take("");
        //~^ J11003 verbose-diags-at-the-invocation
        Target.take("");
        //~^ J11003 verbose-diags-at-the-invocation
    }
}
