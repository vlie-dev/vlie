//! from: commons-io/IOBaseStreamTest.java
//! tests: J10003 recursive-stream-capture
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e2b8e651f75eb393
import java.util.stream.BaseStream;

class RecursiveStreamCapture {
    interface Source<S extends BaseStream<String, S>> {
        BaseStream<String, S> get();
    }

    <T, S extends BaseStream<T, S>> void accept(BaseStream<T, S> stream) {}

    void check(BaseStream<String, ? extends BaseStream<String, ?>> input,
               Source<? extends BaseStream<String, ?>> source) {
        accept(input);
        accept(source.get());
    }
}
