//! tests: J11015 verbose-diagnostics
//! options: -Xdiags:verbose
//! verdict: javac 27.0.1.1 reject h=27a18cafd7501261 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@11:9 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@13:9 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@16:9 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.method)@18:14
class Job {
    Job(Integer id) {
    }
}

class Scheduler {
    void schedule(Scheduler other) {
        new Job("one") {};
//      ^ J11003
        new Job(
//      ^ J11003
            "two") {};
        new Job("three");
//      ^ J11003
        other.start("four");
//           ^ J11003
    }

    void start(int delay) {
    }
}
