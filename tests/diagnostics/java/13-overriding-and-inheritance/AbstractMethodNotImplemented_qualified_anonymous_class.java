//! verdict: javac 27.0.1.1 reject h=a58838c004e931a9 compiler.err.does.not.override.abstract@10:55
class Outer<T> {
    abstract class Task {
        abstract T run();
    }
}

class Use {
    void make(Outer<String> outer) {
        Outer<String>.Task missing = outer.new Task() {
//                                                    ^ J13008 qualified-anonymous-class
        };
        Outer<String>.Task done = outer.new Task() {
            @Override
            String run() {
                return "done";
            }
        };
    }
}
