//! tests: J23001 inner-class-method-declares-the-exception
//! expect: none
//! verdict: javac 27.0.1.1 accept h=523e8bfad0691884
class Scheduler {
    static Object tick = new Object() {
        void pause() throws InterruptedException {
            Thread.sleep(1);
        }
    };

    void start() {
        class Worker {
            void work() throws Exception {
                Thread.sleep(1);
            }
        }
    }
}
