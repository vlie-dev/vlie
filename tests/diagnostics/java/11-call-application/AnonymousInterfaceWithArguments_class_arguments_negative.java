//! tests: J11010 anonymous-class-of-a-class-with-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6d013d39b57e764c
class Launcher {
    static class Job {
        Job(int priority) {
        }
    }

    Object job = new Job(3) {
    };
    Runnable task = new Runnable() {
        public void run() {
        }
    };
}
