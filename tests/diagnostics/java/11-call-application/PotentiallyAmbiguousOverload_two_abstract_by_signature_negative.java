//! tests: J11009 two-abstract-by-signature
//! expect: none
//! xlint: overloads
//! verdict: javac 27.0.1.1 accept h=99c121f0cc6cc9aa
import java.util.function.Consumer;
import java.util.function.Function;

interface Split extends Consumer<String> {
    void accept(Integer i);
}

interface Level extends Consumer<String> {}

interface TwoLevels extends Level {
    void accept(CharSequence s);
}

interface Generic<T> {
    void f(T t);
}

interface Substituted extends Generic<String> {
    void f(Integer i);
}

class TwoAbstract {
    void split(Split s) {}
    void split(Function<String, Integer> f) {}

    void levels(TwoLevels s) {}
    void levels(Function<String, Integer> f) {}

    void substituted(Substituted s) {}
    void substituted(Function<String, Integer> f) {}
}
