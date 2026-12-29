//! tests: J09015 annotated-after-type-parameters
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=b25069a8cdd67aa4
class Holder {
    // `@SafeVarargs` after the type parameters vouches for the method, and
    // `@SuppressWarnings` there covers it, as either does among the modifiers.
    static <T> @SafeVarargs void trusted(T... xs) {}

    <T> @SuppressWarnings("unchecked") void suppressed(T... xs) {}
}
