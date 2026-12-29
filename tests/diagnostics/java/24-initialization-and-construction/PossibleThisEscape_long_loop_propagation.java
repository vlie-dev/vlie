//! tests: J24011 long-loop-propagation
//! xlint: this-escape
//! verdict: javac 27.0.1.1 accept h=a07bc22e0e31ed57 compiler.warn.possible.this.escape@30:26
// ===== file: p/Registry.java =====
package p;

public class Registry {
    public static void add(Object o) {}
}
// ===== file: p/LongLoop.java =====
package p;

public class LongLoop {
    public LongLoop(boolean c) {
        Object v0 = null, v1 = null, v2 = null, v3 = null, v4 = null;
        Object v5 = null, v6 = null, v7 = null, v8 = null, v9 = null;
        Object v10 = null, v11 = null, v12 = null, v13 = null, v14 = null;
        Object v15 = null, v16 = null, v17 = null, v18 = null, v19 = null;
        Object v20 = null, v21 = null, v22 = null, v23 = null, v24 = null;
        Object v25 = null, v26 = null, v27 = null, v28 = null, v29 = null;
        Object v30 = null, v31 = null, v32 = null, v33 = null, v34 = null;
        Object v35 = null, v36 = null, v37 = null, v38 = null, v39 = null;
        Object v40 = null, v41 = null, v42 = null, v43 = null, v44 = null;
        Object v45 = null, v46 = null, v47 = null, v48 = null, v49 = null;
        Object v50 = null, v51 = null, v52 = null, v53 = null, v54 = null;
        Object v55 = null, v56 = null, v57 = null, v58 = null, v59 = null;
        Object v60 = null, v61 = null, v62 = null, v63 = null, v64 = null;
        Object v65 = null, v66 = null, v67 = null, v68 = null, v69 = null;
        while (c) {
            Registry.add(v69);
            //~^ J24011 long-loop-propagation
            v69 = v68; v68 = v67; v67 = v66; v66 = v65; v65 = v64;
            v64 = v63; v63 = v62; v62 = v61; v61 = v60; v60 = v59;
            v59 = v58; v58 = v57; v57 = v56; v56 = v55; v55 = v54;
            v54 = v53; v53 = v52; v52 = v51; v51 = v50; v50 = v49;
            v49 = v48; v48 = v47; v47 = v46; v46 = v45; v45 = v44;
            v44 = v43; v43 = v42; v42 = v41; v41 = v40; v40 = v39;
            v39 = v38; v38 = v37; v37 = v36; v36 = v35; v35 = v34;
            v34 = v33; v33 = v32; v32 = v31; v31 = v30; v30 = v29;
            v29 = v28; v28 = v27; v27 = v26; v26 = v25; v25 = v24;
            v24 = v23; v23 = v22; v22 = v21; v21 = v20; v20 = v19;
            v19 = v18; v18 = v17; v17 = v16; v16 = v15; v15 = v14;
            v14 = v13; v13 = v12; v12 = v11; v11 = v10; v10 = v9;
            v9 = v8; v8 = v7; v7 = v6; v6 = v5; v5 = v4;
            v4 = v3; v3 = v2; v2 = v1; v1 = v0; v0 = this;
        }
    }
}
