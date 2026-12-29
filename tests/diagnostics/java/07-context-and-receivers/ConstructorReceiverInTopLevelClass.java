//! verdict: javac 27.0.1.1 reject h=e21315f4a13d8fe1 compiler.err.receiver.parameter.not.applicable.constructor.toplevel.class@3:21
class Account {
    Account(Account this) { }
//~^ J07010 top-level-class-constructor
}
