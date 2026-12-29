//! tests: J06007 supertype-through-own-type-import-on-demand
//! verdict: javac 27.0.1.1 reject h=078f0d88471ba908 compiler.err.cant.resolve(-,kindname.class)@10:17
package p;

import p.A.*;

// The on-demand import brings in only the member types `A` declares (JLS
// 7.5.2), so resolving `Missing` never asks for `A`'s superclass, the name
// being resolved (JLS 8.1.4).
class A extends Missing {}
             // ^ J06007 supertype-through-own-type-import-on-demand
