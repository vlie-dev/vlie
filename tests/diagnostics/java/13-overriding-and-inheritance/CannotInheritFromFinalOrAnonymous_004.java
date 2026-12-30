//! tests: J13011 nested-class-shadows-final
//! expect: none
//! verdict: javac 27.0.1.1 accept h=50109b8d6c35779b
final class Base {} class Outer { static class Base {} static class Sub extends Base {} }
