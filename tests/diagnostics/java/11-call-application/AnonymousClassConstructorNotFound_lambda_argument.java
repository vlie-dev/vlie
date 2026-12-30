//! tests: J11015 lambda-argument
//! verdict: javac 27.0.1.1 reject h=885417ad637c6f09 compiler.err.cant.resolve.args(-,kindname.constructor)@10:9 compiler.err.prob.found.req(compiler.misc.wrong.number.args.in.lambda,-)@10:19
class Tasks {
    Tasks(Runnable task) {
    }
}

class Scheduler {
    void schedule() {
        new Tasks(x -> x) {
//      ^ J11015 lambda-argument
//                ^ J08026
        };
    }
}
