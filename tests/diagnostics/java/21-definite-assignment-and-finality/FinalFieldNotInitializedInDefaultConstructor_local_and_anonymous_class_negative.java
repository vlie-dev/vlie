//! tests: J21004 local-and-anonymous-class-fields-assigned
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c69efdb696acb5ad
class Holder {
    Object make(int seed) {
        class Local {
            final int count;

            Local() {
                count = seed;
            }
        }
        new Local();
        return new Object() {
            final int size;

            {
                size = seed * 2;
            }
        };
    }
}
