//! tests: J11015 raw-diagnostics
//! options: -XDrawDiagnostics
//! verdict: javac 27.0.1.1 reject h=e14468bda57293f4 compiler.err.cant.apply.symbol(compiler.misc.no.conforming.assignment.exists,kindname.constructor)@11:9
class Job {
    Job(Integer id) {
    }
}

class Scheduler {
    void schedule() {
        new Job("one") {};
//~^ J11003
    }
}
