//! tests: J23001 anonymous-superclass-constructor
//! verdict: javac 27.0.1.1 reject h=520066a6d7e6a4a8 compiler.err.unreported.exception.need.to.catch.or.throw@12:22 compiler.err.unreported.exception.need.to.catch.or.throw@17:9
class Failure extends Exception {
}

class Task {
    Task(int id) throws Failure {
    }
}

class Scheduler {
    Object pending = new Task(1) {
//                   ^ J23001 anonymous-superclass-constructor
    };

    void schedule() {
        new Task(2) {
//      ^ J23001 anonymous-superclass-constructor
        };
    }
}
