//! tests: J13010 superclass-method-wins
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b1e779bd209f5adc
interface Named {
    default String describe() {
        return "named";
    }
}

interface Labeled {
    default String describe() {
        return "labeled";
    }
}

class Base {
    public String describe() {
        return "base";
    }
}

class Both extends Base implements Named, Labeled {}

interface Refined extends Named {
    @Override
    default String describe() {
        return "refined";
    }
}

class Narrowed implements Named, Refined {}
