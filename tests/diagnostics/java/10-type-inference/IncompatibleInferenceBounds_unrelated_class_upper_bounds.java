//! verdict: javac 27.0.1.1 reject h=aa8028dc2d37d293 compiler.err.cant.apply.symbol(compiler.misc.incompatible.upper.bounds,kindname.method)@10:9
import java.util.List;

class Sinks {
    <S> void both(List<? super S> first, List<? super S> second) {}

    void both(Object only) {}

    void run(List<Integer> ints, List<String> strings) {
        both(ints, strings);
        //~^ J10002 unrelated-class-upper-bounds
    }
}
