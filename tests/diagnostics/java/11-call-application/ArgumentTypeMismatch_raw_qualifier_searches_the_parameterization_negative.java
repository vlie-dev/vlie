//! tests: J11003 raw-qualifier-searches-the-parameterization
//! expect: none
//! verdict: javac 27.0.1.1 accept h=41f4a44cbea3ac19
import java.util.ArrayList;
import java.util.Collections;
import java.util.List;
import java.util.function.BiConsumer;
import java.util.function.Supplier;
import java.util.stream.Collector;

abstract class OverloadSet<T> {
    private final List<T> overloads = new ArrayList<>();

    void add(T sig) {
        overloads.add(sig);
    }

    List<T> overloads() {
        return overloads;
    }

    static Collector<Sig, ?, List<Sig>> collect() {
        return Collector.of(
                () -> new SigSet(),
                OverloadSet::add,
                (left, right) -> left,
                o -> Collections.unmodifiableList(o.overloads()));
    }

    interface Sig {}

    static final class SigSet extends OverloadSet<Sig> {
        @Override
        void add(Sig sig) {
            super.add(sig);
        }
    }
}

class RawQualifier {
    static class G<T> {
        void add(T t) {}

        static void inside() {
            take(Sub::new, G::add);
            plain(G::add);
        }
    }

    static class Sub extends G<String> {}

    static <A> void take(Supplier<A> s, BiConsumer<A, String> c) {}

    static void plain(BiConsumer<Sub, String> c) {}

    void outside() {
        take(Sub::new, G::add);
        plain(G::add);
    }
}
