//! tests: J13012 implements-abstract-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=20d944cd9f07cf5b
// `@Override` on a method implementing an *abstract* method declared by a
// nested abstract base class. JLS 8.4.8.1: a concrete method overrides an
// abstract one exactly as it overrides a concrete one, so `@Override` is
// correct here. jackson-databind's ExistingPropertyTest has this shape.
class T {
    static abstract class Animal {
        public abstract String getType();
    }

    static class Dog extends Animal {
        @Override
        public String getType() {
            return "doggie";
        }
    }

    static abstract class Car {
        public String getType() { return "car"; }
    }

    static class Sedan extends Car {
        @Override
        public String getType() {
            return "sedan";
        }
    }
}
