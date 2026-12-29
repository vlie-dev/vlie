//! tests: J08003 wrapper-receiver
//! expect: none
//! verdict: javac 25.0.5 accept h=21cda60c6efb9b76
class CannotDereferenceWrapperReceiver {
    String f(Integer x) {
        return x.toString();
    }
}
