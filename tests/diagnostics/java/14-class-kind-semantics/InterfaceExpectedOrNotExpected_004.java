//! tests: J14009 qualified-class-beside-interface
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9f237493e957b728
interface Iterator {} class Outer { static class Iterator {} static class Sub extends Outer.Iterator {} }
