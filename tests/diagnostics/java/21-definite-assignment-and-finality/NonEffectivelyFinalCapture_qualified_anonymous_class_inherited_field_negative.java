//! tests: J21007 qualified-anonymous-class-inherited-field
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8c3e01e840e13a91
class Generic<T> {
    class Nested {
        int anotherVar = 2;
    }

    class Holder<U> {
        class Deep {
            int variable = 1;
        }
    }
}

class Use {
    void test() {
        int anotherVar = 1;
        int variable = 1;
        Generic<Integer>.Nested a = new Generic<Integer>().new Nested() {
            void method() {
                anotherVar += 1;
            }
        };
        Generic<Integer>.Holder<String>.Deep b =
                new Generic<Integer>().new Holder<String>().new Deep() {
            void method() {
                variable += 1;
            }
        };
        Generic<Integer> outer = new Generic<>();
        Generic<Integer>.Nested c = outer.new Nested() {
            void method() {
                anotherVar = anotherVar + 1;
            }
        };
    }
}
