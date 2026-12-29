//! tests: J11001 anonymous-class-overload
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1c7f16889f0c418c
interface Named {
    String name();
}

class Overloads {
    static Named named(String name) {
        return new Named() {
            @Override
            public String name() {
                return name;
            }

            @Override
            public boolean equals(Object other) {
                return other instanceof Named && equals(name, ((Named) other).name());
            }

            @Override
            public int hashCode() {
                return name.hashCode();
            }

            private boolean equals(Object a, Object b) {
                return a == null ? b == null : a.equals(b);
            }
        };
    }
}
