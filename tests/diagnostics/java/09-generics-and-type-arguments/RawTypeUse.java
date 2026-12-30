//! tests: J09010 generic-type-named-without-arguments
//! xlint: rawtypes
//! verdict: javac 27.0.1.1 accept h=e3c42bb7e3ee6229 compiler.warn.raw.class.use@9:22 compiler.warn.raw.class.use@11:5 compiler.warn.raw.class.use@13:5 compiler.warn.raw.class.use@15:10 compiler.warn.raw.class.use@17:8 compiler.warn.raw.class.use@21:27 compiler.warn.raw.class.use@23:9
import java.util.ArrayList;
import java.util.Iterator;
import java.util.List;
import java.util.Map;

class Holder extends ArrayList {
//~^ J09010 generic-type-named-without-arguments
    List items;
    //~^ J09010 generic-type-named-without-arguments
    List[] lists;
    //~^ J09010 generic-type-named-without-arguments
    List<List> nested;
    //~^ J09010 generic-type-named-without-arguments
    Map.Entry entry;
    //~^ J09010 generic-type-named-without-arguments

    void run() {
        Object made = new ArrayList();
        //~^ J09010 generic-type-named-without-arguments
        Iterator it = null;
        //~^ J09010 generic-type-named-without-arguments
    }
}
