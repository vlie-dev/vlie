//! tests: J23001 anonymous-superclass-constructor-handled
//! expect: none
//! verdict: javac 25.0.5 accept h=b1b793341bd0985d
class Failure extends Exception {
}

class Task {
    Task(int id) throws Failure {
    }

    Task() {
    }
}

class Scheduler {
    Object idle = new Task() {
    };

    Scheduler() throws Failure {
    }

    Object pending = new Task(1) {
    };

    void schedule() throws Failure {
        new Task(2) {
        };
    }

    void retry() {
        try {
            new Task(3) {
            };
        } catch (Failure e) {
        }
    }
}
