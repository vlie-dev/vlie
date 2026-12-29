//! tests: J13008 class-file-generic-supertype-implementation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=00967df38ec20ffe
import java.util.Spliterator;
import java.util.function.Consumer;
import java.util.function.IntConsumer;

abstract class PrimitiveBase<T, C, S extends Spliterator.OfPrimitive<T, C, S>>
        implements Spliterator.OfPrimitive<T, C, S> {
    public final boolean tryAdvance(C consumer) {
        return false;
    }

    public final void forEachRemaining(C consumer) {}

    public boolean tryAdvance(Consumer<? super T> action) {
        return false;
    }

    public S trySplit() {
        return null;
    }

    public long estimateSize() {
        return 0;
    }

    public int characteristics() {
        return 0;
    }
}

final class Ints extends PrimitiveBase<Integer, IntConsumer, Spliterator.OfInt>
        implements Spliterator.OfInt {}
