//! tests: J10002 primitive-array-generic-varargs
//! expect: none
//! verdict: javac 27.0.1.1 accept h=39f5a81f3e5637f7
import java.util.Arrays;
import java.util.List;
class PrimArrayVarargs {
    List<byte[]> wrap(byte[] key) {
        return Arrays.asList(key);
    }
}
