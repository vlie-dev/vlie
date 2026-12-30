//! tests: J11003 nested-wildcard-callable
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6a57a1831ca21a84
import java.util.concurrent.Callable;

interface Engine {
    interface Dispatcher {
        void accept(Callable<? extends Callable<? extends Materializable>> work);

        interface Materializable {}
    }

    abstract class AbstractBase implements Engine {}

    class Default extends AbstractBase {
        void run(Dispatcher dispatcher) {
            dispatcher.accept(new Preprocessor());
        }

        private class Preprocessor implements Callable<Callable<? extends Dispatcher.Materializable>> {
            public Callable<? extends Dispatcher.Materializable> call() {
                return new Resolved();
            }

            private class Resolved implements Callable<Dispatcher.Materializable> {
                public Dispatcher.Materializable call() {
                    return null;
                }
            }
        }
    }
}
