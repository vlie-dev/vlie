//! tests: J13008 generic-superclass-implementation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=10dad9b687bd777a
import java.util.function.IntConsumer;

interface Prim<T, C> {
    boolean advance(C consumer);
}

interface PrimInt extends Prim<Integer, IntConsumer> {
    boolean advance(IntConsumer consumer);
}

abstract class Base<T, C> implements Prim<T, C> {
    public final boolean advance(C consumer) {
        return false;
    }
}

final class Impl extends Base<Integer, IntConsumer> implements PrimInt {}
