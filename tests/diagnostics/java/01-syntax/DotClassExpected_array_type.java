//! verdict: javac 27.0.1.1 reject h=28e77cbcafd5ace3 compiler.err.unexpected.type@3:19 compiler.err.dot.class.expected@3:22
class Literals {
    int size = int[] + 3;
//~^ J01089 primitive-array-type-as-a-value
//~^^ J08006 primitive-array-type-as-a-value
}
