//! tests: J01026 nested-generic-member-declarations
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b63d632339481df9
interface Constructed {
    <T extends Comparable<T>> T choose(final T value) throws Exception;
    default String build(String value) {
        final String result = (value);
        var copy = result;
        return copy;
    }
    default int grouped(int i) {
        Integer plus = (Integer)(++i);
        Integer minus = (Integer)(--i);
        java.util.function.IntUnaryOperator f = (java.util.function.IntUnaryOperator)x->x;
        Runnable r = (Runnable)this::run;
        String joined = (""+(java.util.function.IntUnaryOperator)x->x)+"c";
        return (switch(i){default->"b";}).length();
    }

    void run();
}
