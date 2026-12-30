//! expect: none
//! tests: J01090 primitive-without-dimension
//! verdict: javac 27.0.1.1 accept h=9e073ad4019b9f9f
class Primitives {
    Object sized = new int[1];
    Object initialized = new int[] {1};
}
