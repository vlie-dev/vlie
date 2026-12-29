//! verdict: javac 27.0.1.1 reject h=94f6cd675632ad36 compiler.err.incorrect.receiver.type@3:27 compiler.err.varargs.and.receiver@3:35
class Receivers {
    void varargs(Receivers... this) {}
//~^ J01086 varargs-receiver
//~^^ J01097 varargs-receiver-type
}
