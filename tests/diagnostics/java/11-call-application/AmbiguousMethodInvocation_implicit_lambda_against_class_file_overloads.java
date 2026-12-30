//! verdict: javac 27.0.1.1 reject h=727cd0f5f33db17f compiler.err.ref.ambiguous@33:13
// ===== file: classpath/lib/lib/JSeq.java =====
package lib;

import java.util.Comparator;
import java.util.function.Function;
import java.util.function.ToIntFunction;

public interface JSeq<T> {
    T maxBy(Comparator<? super T> comparator);

    <U extends Comparable<? super U>> T maxBy(Function<? super T, ? extends U> key);

    static JSeq<Character> of(char... chars) {
        return null;
    }

    static void amb(Function<String, Integer> function) {}

    static void amb(ToIntFunction<String> function) {}
}
// ===== file: Use.java =====
// Overloads read from a class file are compared as source overloads are: the
// implicitly typed lambda leaves both `amb` methods applicable and neither more
// specific, and `maxBy`'s nested `comparingInt` call decides nothing before
// selection, so only the `Comparator` overload applies.
import java.util.Comparator;
import lib.JSeq;

class Use {
    void use() {
        Character max = JSeq.of('1', '2').maxBy(Comparator.comparingInt(i -> i));
        JSeq.amb(s -> 1);
//          ^ J11006 implicit-lambda-against-class-file-overloads
        JSeq.amb((String s) -> 1);
    }
}
