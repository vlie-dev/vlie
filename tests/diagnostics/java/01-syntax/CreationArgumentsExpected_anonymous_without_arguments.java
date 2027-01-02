//! verdict: javac 27.0.1.1 reject h=dde571a3dfb7d85b compiler.err.expected2@3:31
class AnonymousWithoutArguments {
    Object value = new Object {};
//~^ J01090 anonymous-creation-without-arguments
}
