//! verdict: javac 27.0.1.1 reject h=1b694166ef5cd9d4 compiler.err.unexpected.type@3:19 compiler.err.dot.class.expected@3:22
class Literals {
    Object type = int;
//~^ J01089 primitive-type-as-a-value
//~^^ J08006 primitive-type-as-a-value
}
