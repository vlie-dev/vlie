//! verdict: javac 25.0.5 reject h=5c079b08689b19ea compiler.err.expected@3:28 compiler.err.expected@4:30 compiler.err.expected@4:32
class Primitives {
    Object single = new int; //~ J01090 primitive-without-dimension
    Object reported = new int(); //~ J01001
}
