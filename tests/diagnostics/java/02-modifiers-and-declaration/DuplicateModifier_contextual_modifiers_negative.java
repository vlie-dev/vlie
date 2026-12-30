//! expect: none
//! tests: J02008 repeated-contextual-modifier
//! verdict: javac 27.0.1.1 accept h=2146aae6d615ca8d
sealed interface A permits B, C {}

non-sealed interface B extends A {}

sealed interface C extends A permits D {}

final class D implements C {
    int non, sealed;

    int difference() {
        return non-sealed;
    }
}
