//! verdict: javac 25.0.5 reject h=d8b3d980fe8fc225 compiler.err.non.canonical.constructor.invoke.another.constructor@7:5
record Box<T>(T value) {
    Box(T value) {
        this.value = value;
    }

    Box(int value) {
//~^ J14026 non-canonical-constructor-without-this-call
    }
}
