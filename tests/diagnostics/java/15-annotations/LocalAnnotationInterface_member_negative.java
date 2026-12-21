//! tests: J15009 member-annotation-interface
//! expect: none
//! verdict: javac 25.0.5 accept h=2c1b1fa49d1db1d3
class Host {
    @interface Marker {}

    static class Nested {
        @interface Inner {}
    }
}
