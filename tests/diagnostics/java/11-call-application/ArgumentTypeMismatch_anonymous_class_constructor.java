//! verdict: javac 27.0.1.1 reject h=cde94744ec2e7d8e compiler.err.cant.resolve.args(-,kindname.constructor)@9:9 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@9:18
abstract class Task {
    Task(Integer id) {
    }
}

class Runner {
    void run() {
        new Task("one") {};
//               ^ J11003 anonymous-class-constructor
//      ^ J11015
    }
}
