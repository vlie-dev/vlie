//! tests: J14009 nested-interface-shadows-class
//! expect: none
//! verdict: javac 25.0.5 accept h=76cfb830d36f3a05
class Record {} class Outer { interface Record {} static class Impl implements Record {} static class Deep { static class Inner implements Record {} } }
