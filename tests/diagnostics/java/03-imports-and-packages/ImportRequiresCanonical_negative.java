//! expect: none
//! verdict: javac 25.0.5 accept h=234aa3cef5ac4e71
package p;
import p.Base.Inner;
class Base { static class Inner {} }
class Derived extends Base {}
