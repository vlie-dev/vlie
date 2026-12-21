//! tests: J14010 nested-class-shadows-enum
//! expect: none
//! verdict: javac 25.0.5 accept h=17656b9bec08fe34
enum Color {} class Outer { static class Color {} static class Sub extends Color {} }
