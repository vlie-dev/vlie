//! verdict: javac 27.0.1.1 reject h=41fd6da40530cb97 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@9:9
class Task {
    Task(int id) {
    }
}

class Runner {
    void run() {
        new Task(1, 2) {};
        //~^ J11001 anonymous-class-constructor
    }
}
