//! tests: J08010 inherited-overload-takes-the-reference
//! expect: none
//! verdict: javac 27.0.1.1 accept h=98d321bd6408921d
import java.util.function.BiFunction;
import java.util.function.Function;

final class Pair<A, B> {
    B second() { return null; }
}

interface Mapping<K, V> {
    default <U> Iterable<U> map(Function<? super Pair<K, V>, ? extends U> mapper) { return null; }

    <K2, V2> Mapping<K2, V2> map(BiFunction<? super K, ? super V, Pair<K2, V2>> mapper);
}

abstract class Tree<K, V> implements Mapping<K, V> {
    @Override
    public <K2, V2> Tree<K2, V2> map(BiFunction<? super K, ? super V, Pair<K2, V2>> mapper) { return null; }
}

class Values {
    static Iterable<Integer> of(Tree<String, Integer> tree) {
        return tree.map(Pair::second);
    }
}
