//! from: error-prone/ASTHelpers.java
//! tests: J10002 local-overloaded-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=169ee64499354652
import java.util.Collection;
import java.util.function.BiConsumer;
import java.util.stream.Stream;

class LocalOverloadedReference {
    static <A, B> void pair(Stream<A> a, Stream<B> b, BiConsumer<? super A, ? super B> op) {}

    void run() {
        class Worker {
            void add(Collection<String> a, Collection<String> b) {
                pair(a.stream(), b.stream(), this::add);
            }
            void add(String a, String b) {}
        }
    }
}
