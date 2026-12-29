//! tests: J08023 one-return-substitutable-for-the-other
//! expect: none
//! verdict: javac 27.0.1.1 accept h=dc2e20c739ac6fc1
class Targets {
    interface Source {
        Object get();
    }

    interface Named {
        String get();
    }

    interface Both extends Source, Named { }

    Both both = () -> "x";
}
