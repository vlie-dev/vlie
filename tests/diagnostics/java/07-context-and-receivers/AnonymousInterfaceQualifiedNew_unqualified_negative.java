//! tests: J07008 unqualified-anonymous-class-of-member-interface
//! expect: none
//! verdict: javac 27.0.1.1 accept h=eb8675537b3a5946
class Outer {
    interface Listener {}
    Object listener = new Listener() {};
    Object named = new Outer.Listener() {};
}
