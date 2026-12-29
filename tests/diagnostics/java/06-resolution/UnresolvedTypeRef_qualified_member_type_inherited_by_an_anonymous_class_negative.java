//! tests: J06007 qualified-member-type-inherited-by-an-anonymous-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=335c18d6ba5bbc92
import java.util.concurrent.Future;

// byte-buddy's `new Cancelable.ForFuture(...)` in an anonymous
// `ResubmissionScheduler`: the anonymous class inherits the member type
// `Cancelable` from the interface it implements, so a qualified name headed
// by it resolves in the class's body (JLS 6.5.5.2, 8.5).
interface Agent {
    interface Strategy {
        interface Scheduler {
            boolean isAlive();

            Cancelable schedule(Runnable job);

            interface Cancelable {
                void cancel();

                class ForFuture implements Cancelable {
                    ForFuture(Future<?> future) {}

                    public void cancel() {}
                }
            }
        }
    }
}

class Use {
    Object m(Future<?> f) {
        return new Agent.Strategy.Scheduler() {
            public boolean isAlive() {
                return true;
            }

            public Cancelable schedule(final Runnable job) {
                Cancelable.ForFuture direct = new Cancelable.ForFuture(f);
                direct.cancel();
                return (Cancelable.ForFuture) direct;
            }
        };
    }
}
