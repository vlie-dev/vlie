//! tests: J14037 member-type-shadows-type-variable
//! expect: none
//! verdict: javac 25.0.5 accept h=9a9010784970a920
class Outer<T> {
    static sealed class Shape permits T {}

    static final class T extends Shape {}
}
