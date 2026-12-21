//! tests: J29005 more-than-a-method
//! expect: none
//! xlint: -XDfind=lambda
//! verdict: javac 25.0.5 accept h=b2268180122713f9
class Tasks {
    interface Task {
        void run();
    }

    abstract static class Job {
        abstract void run();
    }

    Task withField = new Task() {
        int runs;

        public void run() {
            runs++;
        }
    };

    Job ofClass = new Job() {
        void run() { }
    };
}
