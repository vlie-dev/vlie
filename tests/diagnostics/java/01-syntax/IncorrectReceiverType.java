//! verdict: javac 27.0.1.1 reject h=728877d4958a7bcc compiler.err.incorrect.receiver.type@3:20
class Receivers {
    void wrongType(String this) {}
//~^ J01097 receiver-of-another-type
}
