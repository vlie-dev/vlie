//! tests: J09014 safe-varargs-array-converted
//! xlint: varargs
//! verdict: javac 27.0.1.1 accept h=4309bf2ddf29ff16 compiler.warn.varargs.unsafe.use.varargs.param@9:36 compiler.warn.varargs.unsafe.use.varargs.param@11:24 compiler.warn.varargs.unsafe.use.varargs.param@13:26 compiler.warn.varargs.unsafe.use.varargs.param@15:31 compiler.warn.varargs.unsafe.use.varargs.param@17:29 compiler.warn.varargs.unsafe.use.varargs.param@20:23 compiler.warn.varargs.unsafe.use.varargs.param@28:20 compiler.warn.varargs.unsafe.use.varargs.param@34:20
import java.util.List;

class Holder {
    @SafeVarargs
    static <T> void convert(boolean c, T... elems) {
        Object[] cast = (Object[]) elems;
        //~^ J09014 safe-varargs-array-converted
        boolean test = elems instanceof Object;
        //~^ J09014 safe-varargs-array-converted
        Object pattern = elems instanceof Object[] all ? all : null;
        //~^ J09014 safe-varargs-array-converted
        Object[][] nested = { elems };
        //~^ J09014 safe-varargs-array-converted
        Object either = c ? elems : null;
        //~^ J09014 safe-varargs-array-converted
        Object chosen = switch (cast.length) {
            case 0 -> elems;
            //~^ J09014 safe-varargs-array-converted
            default -> null;
        };
    }

    @SafeVarargs
    private void kept(List<String>... lists) {
        Object o = lists;
        //~^ J09014 safe-varargs-array-converted
    }

    @SafeVarargs
    Holder(List<String>... lists) {
        Object o = lists;
        //~^ J09014 safe-varargs-array-converted
    }
}
