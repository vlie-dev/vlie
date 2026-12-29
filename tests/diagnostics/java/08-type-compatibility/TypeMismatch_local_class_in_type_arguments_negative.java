//! tests: J08001 local-class-in-type-arguments
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b762556429000142
abstract class Token<T> {
    boolean isSubtypeOf(Token<?> other) {
        return true;
    }
}

class TwoTypeArgs<K, V> {}

class Tokens {
    static boolean subtype() {
        class TwoTypeArgs<K, V> {}
        class StringFirst<V> extends TwoTypeArgs<String, V> {}
        Token<TwoTypeArgs<?, ?>> supertype = new Token<TwoTypeArgs<?, ?>>() {};
        Token<StringFirst<String>> subtype = new Token<StringFirst<String>>() {};
        return subtype.isSubtypeOf(supertype);
    }

    static void twoStage() {
        class ForTwoStage<A extends Number> {
            void verify() {}
        }
        new ForTwoStage<Integer>().verify();
        new ForTwoStage<Integer>() {}.verify();
    }
}
