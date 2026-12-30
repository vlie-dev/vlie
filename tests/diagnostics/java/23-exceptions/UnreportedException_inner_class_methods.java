//! tests: J23001 anonymous-class-method-in-field-initializer
//! tests: J23001 anonymous-class-method-in-method
//! tests: J23001 local-class-method
//! verdict: javac 27.0.1.1 reject h=d797723a78391adc compiler.err.unreported.exception.need.to.catch.or.throw@8:25 compiler.err.unreported.exception.need.to.catch.or.throw@16:29 compiler.err.unreported.exception.need.to.catch.or.throw@22:29
class Scheduler {
    static Runnable tick = new Runnable() {
        public void run() {
            Thread.sleep(1);
//~^ J23001 anonymous-class-method-in-field-initializer
        }
    };

    void start() {
        Runnable task = new Runnable() {
            public void run() {
                Thread.sleep(1);
//~^ J23001 anonymous-class-method-in-method
            }
        };
        class Worker {
            void work() {
                Thread.sleep(1);
//~^ J23001 local-class-method
            }
        }
    }
}
