//! verdict: javac 27.0.1.1 reject h=fe7b7cc1f03a401b compiler.err.cant.resolve.args(-,kindname.constructor)@16:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@16:17 compiler.err.cant.resolve.args(-,kindname.constructor)@19:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@19:18 compiler.err.cant.resolve.args(-,kindname.constructor)@25:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@27:13
abstract class Task {
    Task(Integer id) {
    }

    abstract void run();
}

class Job {
    Job(Integer id) {
    }
}

class Scheduler {
    void schedule() {
        new Job("one") {};
//      ^ J11015 rejected-argument
//              ^ J11003
        new Task("two") {
//      ^ J11015 rejected-argument
//               ^ J11003
            void run() {
            }
        };
        new Job(
//      ^ J11015 rejected-argument
            "three") {};
//          ^ J11003
    }
}
