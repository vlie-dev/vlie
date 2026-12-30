//! tests: J13006 type-variable-throws
//! expect: none
//! verdict: javac 27.0.1.1 accept h=cc5732c4a633ea75
import java.io.IOException;

interface Action {
    <X extends Exception> void perform(Class<X> kind) throws X;
}

class Concrete implements Action {
    public <Y extends Exception> void perform(Class<Y> kind) throws Y {}
}

abstract class Supplier2<T, E extends Throwable> {
    abstract T get() throws E;
}

class Reader2 extends Supplier2<String, IOException> {
    String get() throws IOException {
        return "";
    }
}

class RawReader extends Supplier2 {
    Object get() throws Throwable {
        return null;
    }
}
