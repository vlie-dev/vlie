//! tests: J14009 qualified-class-beside-interface
//! expect: none
//! verdict: javac 25.0.5 accept h=9f237493e957b728
interface Iterator {} class Outer { static class Iterator {} static class Sub extends Outer.Iterator {} }
