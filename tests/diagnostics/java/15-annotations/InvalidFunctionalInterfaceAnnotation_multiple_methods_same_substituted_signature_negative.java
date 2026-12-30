//! expect: none
//! verdict: javac 27.0.1.1 accept h=10f6e24ec84257ab
interface I<T, K extends Integer> { void m(T t); void m(K k); } @FunctionalInterface interface J extends I<Integer, Integer> {}
