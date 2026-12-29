//! tests: J10002 unjoined-lambda-adds-no-provisional-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0bd24cd350a72b20
// No nested call joins `printList`, and the implicitly typed lambda still adds
// only its body's constraints: `T` is the capture of the cast's wildcard, and
// `obj -> write(obj)` is checked against `Consumer<CAP>`, never against a
// `Consumer<Object>` it got alone (spoon's `ElementPrinterHelper`).
import java.util.Arrays;
import java.util.Collection;
import java.util.function.Consumer;

class UnjoinedLambdaAddsNoProvisionalType {
    <T> void printList(Iterable<T> iterable, String keyword, Consumer<T> printer) {}

    void write(Object value) {}

    void print(Object value) {
        if (value instanceof Collection) {
            printList((Collection<?>) value, null, obj -> write(obj));
        } else if (value instanceof Object[]) {
            printList(Arrays.asList((Object[]) value), null, obj -> write(obj));
        }
    }
}
