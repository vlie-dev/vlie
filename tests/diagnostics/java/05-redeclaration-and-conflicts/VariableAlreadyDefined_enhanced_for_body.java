//! tests: J05005 local-redeclares-enhanced-for-variable
//! verdict: javac 27.0.1.1 reject h=8e48ee3e335a239a compiler.err.already.defined(-,kindname.variable)@14:17
class EnhancedForRedeclaration {
    interface Produce {
        int[] values(int seed);
    }

    int[] select(Produce produce) {
        return produce.values(1);
    }

    void loop() {
        for (int item : select(item -> new int[] {item})) {
            int item = 1;
            //~^ J05005 local-redeclares-enhanced-for-variable
        }
        int item = 2;
    }
}
