//! expect: none
//! tests: J08007 intersection-primitive-and-local-convertible
//! verdict: javac 27.0.1.1 accept h=827c5395e84d4ead

import java.io.Serializable;

class CastsConvertible {
    @SuppressWarnings("rawtypes")
    <S extends Short, N extends Number> void goodCasts(
            Object o,
            Comparable<Integer> compInt,
            Comparable compRaw,
            S shortTp,
            N numTp) {
        class LocalOpen {}
        interface LocalIface {}
        var anon = new Object() {};

        LocalOpen lo = (LocalOpen) o;

        LocalIface c1 = (LocalIface) lo;
        LocalIface c2 = (LocalIface) anon;
        boolean b1 = anon instanceof LocalIface;
        int i1 = (int) (Number & Serializable) o;
        int i2 = (int) compInt;
        int i3 = (int) compRaw;
        int i4 = (int) shortTp;
        int i5 = (int) numTp;
    }
}
