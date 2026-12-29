//! tests: J11006 unrelated-interface-methods-at-different-depths
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a5aa5361cc46c856
// Near miss: `Builder` inherits `S.build()` one level down and, through
// `C`, `Sdk.build()` two levels down. Neither interface extends the other,
// so neither method overrides the other and both are members (JLS 9.4.1),
// and the call picks `Sdk<String>.build()` by its return type (JLS
// 15.12.2.5), so `.length()` is `String`'s.
interface Base {
    Object build();
}

interface S extends Base {
    Object build();
}

interface Sdk<T> {
    T build();
}

interface C<T> extends Sdk<T> {}

interface Builder extends S, C<String> {}

class Uses {
    int f(Builder b) {
        return b.build().length();
    }
}
