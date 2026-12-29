//! tests: J29005 one-method-body
//! xlint: -XDfind=lambda
//! verdict: javac 27.0.1.1 accept h=162121b227f84b41 compiler.warn.potential.lambda.found@9:28
class Tasks {
    interface Task {
        void run();
    }

    Task task = new Task() {
//~^ J29005 one-method-body
        public void run() { }
    };
}
