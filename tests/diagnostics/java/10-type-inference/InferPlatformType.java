//! expect: none
//! verdict: javac 27.0.1.1 accept h=f9fcd0bffa1e22a9
package test;

class Box {
    void use() {
    }
}

class Factory {
    Box make() {
        return new Box();
    }

    @Nullable
    Box makeNullable() {
        return null;
    }

    @NonNull
    Box makeNonNull() {
        return new Box();
    }
}

class PlatformType {
    void m(@NonNull Factory f) {
        f.make().use();
        f.makeNonNull().use();
    }
}

@interface Nullable {}

@interface NonNull {}
