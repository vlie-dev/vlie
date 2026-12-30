//! tests: J08003 wrapper-receiver
//! expect: none
//! verdict: javac 27.0.1.1 accept h=21cda60c6efb9b76
class CannotDereferenceWrapperReceiver {
    String f(Integer x) {
        return x.toString();
    }
}
