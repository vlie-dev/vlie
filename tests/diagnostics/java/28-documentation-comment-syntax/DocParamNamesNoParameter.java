//! tests: J28024 param-names-no-parameter
//! options: -Xdoclint:reference
//! verdict: javac 27.0.1.1 reject h=e97018d91cd651b9 compiler.err.dc.param.name.not.found@6:12 compiler.err.dc.param.name.not.found@10:15 compiler.err.dc.param.name.not.found@15:16 compiler.err.dc.param.name.not.found@20:15 compiler.err.dc.param.name.not.found@24:19

/** Holds.
 * @param <Z> no such type parameter */
//~^ J28024 param-names-no-parameter
class DocParamNamesNoParameter<T> {
    /** Runs.
     * @param y no such parameter */
    //~^ J28024 param-names-no-parameter
    void run(int x) {}

    /** Runs.
     * @param <x> a value parameter named as a type parameter */
    //~^ J28024 param-names-no-parameter
    void walk(int x) {}

    /** R.
     * @param y no such component */
    //~^ J28024 param-names-no-parameter
    record R(int x) {
        /** Checks.
         * @param z no such component */
        //~^ J28024 param-names-no-parameter
        R {}
    }
}
