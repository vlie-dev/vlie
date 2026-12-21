//! verdict: javac 25.0.5 reject h=4e19adb64f417344 compiler.err.package.not.visible(compiler.misc.not.def.access.does.not.read,-)@10:8
// ===== file: lib/module-info.java =====
module lib { exports util; }
// ===== file: lib/util/Helper.java =====
package util; public class Helper {}
// ===== file: app/module-info.java =====
module app { }
// ===== file: app/main/Main.java =====
package main;
import util.Helper;
//~^ J04003 owner-module-not-required
public class Main { Helper h; }
