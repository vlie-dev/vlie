//! tests: J13018 checked-return
//! tests: J13018 concrete-override-not-repeated
//! expect: none
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=20796936223d48fb
class Box<T> {}
class SubBox<T> extends Box<T> {}

abstract class Base {
    abstract Box<String> covariant();
    abstract <T> Box<T> same();
    abstract Box<?> wildcard();
    abstract <T> Object plain();
    abstract <T> Box<? super T> lower();
}

@SuppressWarnings("rawtypes")
abstract class Sub extends Base {
    SubBox<String> covariant() { return null; }
    <U> Box<U> same() { return null; }
    Box wildcard() { return null; }
    Object plain() { return null; }
    Box<Object> lower() { return null; }
}

abstract class Generic<T> {
    abstract Box<T> box();
    abstract T value();
}

class Bound extends Generic<String> {
    SubBox<String> box() { return null; }
    String value() { return null; }
}

@SuppressWarnings("rawtypes")
class RawSupertype extends Generic {
    Box box() { return null; }
    Object value() { return null; }
}

class Concrete {
    <T extends Concrete> T self() { return null; }
}

class SuppressedOverride extends Concrete {
    @SuppressWarnings("unchecked")
    SuppressedOverride self() { return null; }
}

class InheritsConcreteOverride extends SuppressedOverride {}
