//! tests: J11006 protected-constructor-outside-its-package
//! expect: none
//! verdict: javac 27.0.1.1 accept h=29bc1e5691884528
import java.util.concurrent.ExecutionException;

class Futures {
    static ExecutionException failure() {
        return new ExecutionException(null);
    }
}
