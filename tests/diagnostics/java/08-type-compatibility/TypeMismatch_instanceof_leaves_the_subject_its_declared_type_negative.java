//! tests: J08001 instanceof-leaves-the-subject-its-declared-type
//! expect: none
//! verdict: javac 25.0.5 accept h=f8278c9000745d9e
import java.lang.reflect.InvocationTargetException;

class Unwrap {
    static Throwable root(Throwable t) {
        if (t instanceof InvocationTargetException ite) {
            t = ite.getTargetException();
        }
        if (t instanceof RuntimeException) {
            t = new Exception(t);
        }
        return t;
    }
}
