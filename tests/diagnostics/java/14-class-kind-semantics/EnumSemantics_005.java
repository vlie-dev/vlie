//! tests: J14010 qualified-class-beside-enum
//! expect: none
//! verdict: javac 25.0.5 accept h=717ead8e63557e02
class Base { static class Color {} } class Outer { enum Color { RED } static class Sub extends Base.Color {} }
