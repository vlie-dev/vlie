//! tests: J07006 qualifier-names-a-direct-supertype-no-other-extends
//! expect: none
//! verdict: javac 25.0.5 accept h=d6fab26b4a1d3382
interface Top {
    default void run() {}
}

interface Side {
    default void run() {}
}

class Both implements Top, Side {
    public void run() {
        Top.super.run();
        Side.super.run();
    }
}
