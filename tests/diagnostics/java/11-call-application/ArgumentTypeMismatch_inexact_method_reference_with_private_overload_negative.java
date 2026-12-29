//! tests: J11003 inexact-method-reference-with-an-inaccessible-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d3e0875add5b55dc
import java.util.ArrayList;
import java.util.List;
import java.util.function.Consumer;

interface Seq<T> extends Iterable<T> {
    @Override
    default void forEach(Consumer<? super T> action) {}

    static void copy(Seq<String> seq) {
        List<String> result = new ArrayList<>();
        ArrayList<String> list = new ArrayList<>();
        seq.forEach(result::add);
        seq.forEach(list::add);
    }
}
