//! options: -XDrawDiagnostics -Xdiags:compact
//! verdict: javac 25.0.5 reject h=19e38b4bdb77fb2c compiler.err.cant.resolve.args(-,kindname.constructor)@10:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@10:17
class Job {
    Job(Integer id) {
    }
}

class Scheduler {
    void schedule() {
        new Job("one") {};
//      ^ J11015 compact-over-raw-diagnostics
//              ^ J11003
    }
}
