//! tests: J06007 comment-before-type-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1068026f33e68cfd
// A comment before a type parameter's name is trivia, so the parameter is
// declared under its name alone and the types that use it resolve to it.
class GenericConstructor {
    </** invalid */E extends CharSequence> GenericConstructor(E a, E b) {}

    </* first */ A, /* second */ B> void pair(A a, B b) {}
}
