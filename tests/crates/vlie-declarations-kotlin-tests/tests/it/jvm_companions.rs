// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a companion object puts on the class or interface around it.
//!
//! The expected members are those `javap -p` prints for what kotlinc 2.5
//! compiles from the same source.

use crate::jvm_view::View;

#[test]
fn a_companions_field_has_the_companions_visibility() {
    let view = View::of(
        "
package p
class Public { companion object }
class Internal { internal companion object }
open class Protected { protected companion object Named }
class Private { private companion object }
",
    );
    view.assert_members(
        "Public",
        &[
            "public static final Public.Companion Companion",
            "public Public()",
        ],
    );
    view.assert_members(
        "Internal",
        &[
            "public static final Internal.Companion Companion",
            "public Internal()",
        ],
    );
    view.assert_members(
        "Protected",
        &[
            "protected static final Protected.Named Named",
            "public Protected()",
        ],
    );
    view.assert_members(
        "Private",
        &[
            "private static final Private.Companion Companion",
            "public Private()",
        ],
    );
}

#[test]
fn a_class_holds_its_companions_fields() {
    let view = View::of(
        r#"
package p
class Comp {
    companion object {
        const val CONST: Int = 1
        private const val PRIVATE: Int = 1
        internal const val MODULE: Int = 1
        @JvmField val exposed: String = "x"
        @JvmField var writable: String = "x"
        @JvmField internal val moduleField: String = "x"
        val backing: String = "x"
        var writtenBacking: String = "x"
        val computed: Int get() = 1
        private val own: Int = 1
        val String.extension: Int get() = 1
    }
}
"#,
    );
    view.assert_members(
        "Comp",
        &[
            "public static final Comp.Companion Companion",
            "public static final int CONST",
            "private static final int PRIVATE",
            "public static final int MODULE",
            "public static final String exposed",
            "public static String writable",
            "public static final String moduleField",
            "private static final String backing",
            "private static String writtenBacking",
            "private static final int own",
            "public Comp()",
        ],
    );
    view.assert_members(
        "Comp.Companion",
        &[
            "private Companion()",
            "public final String getBacking()",
            "public final String getWrittenBacking()",
            "public final void setWrittenBacking(String)",
            "public final int getComputed()",
            "public final int getExtension(String)",
        ],
    );
}

#[test]
fn a_private_companions_fields_keep_their_own_visibility() {
    let view = View::of(
        "
package p
class Owner {
    private companion object {
        const val A: Int = 1
        @JvmField val b: Int = 1
        @JvmStatic fun f() {}
        val d: Int = 1
        lateinit var e: String
    }
}
",
    );
    view.assert_members(
        "Owner",
        &[
            "private static final Owner.Companion Companion",
            "public static final int A",
            "public static final int b",
            "private static final int d",
            "public static String e",
            "public Owner()",
            "public static final void f()",
        ],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "private Companion()",
            "public final void f()",
            "public final int getD()",
            "public final String getE()",
            "public final void setE(String)",
        ],
    );
}

#[test]
fn a_protected_member_of_a_companion_is_protected_on_its_class() {
    let view = View::of(
        "
package p
open class Owner {
    companion object {
        @JvmStatic protected fun f() {}
        protected const val A: Int = 1
        @JvmField protected val b: Int = 1
        protected val c: Int = 1
        protected lateinit var d: String
    }
}
",
    );
    view.assert_members(
        "Owner",
        &[
            "public static final Owner.Companion Companion",
            "protected static final int A",
            "protected static final int b",
            "private static final int c",
            "protected static String d",
            "public Owner()",
            "protected static final void f()",
        ],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "private Companion()",
            "protected final void f()",
            "protected final int getC()",
            "protected final String getD()",
            "protected final void setD(String)",
        ],
    );
}

#[test]
fn a_lateinit_field_has_its_setters_visibility() {
    let view = View::of(
        "
package p
open class Members {
    lateinit var open: String
    lateinit var privateSet: String private set
    lateinit var protectedSet: String protected set
    lateinit var internalSet: String internal set
    protected lateinit var family: String
    internal lateinit var module: String
    private lateinit var own: String
}
open class Owner {
    companion object {
        lateinit var open: String
        lateinit var privateSet: String private set
        lateinit var protectedSet: String protected set
        internal lateinit var module: String
    }
}
",
    );
    view.assert_members(
        "Members",
        &[
            "public String open",
            "private String privateSet",
            "protected String protectedSet",
            "public String internalSet",
            "protected String family",
            "public String module",
            "private String own",
            "public Members()",
            "public final String getOpen()",
            "public final void setOpen(String)",
            "public final String getPrivateSet()",
            "public final String getProtectedSet()",
            "protected final void setProtectedSet(String)",
            "public final String getInternalSet()",
            "public final void setInternalSet$main(String)",
            "protected final String getFamily()",
            "protected final void setFamily(String)",
            "public final String getModule$main()",
            "public final void setModule$main(String)",
        ],
    );
    view.assert_members(
        "Owner",
        &[
            "public static final Owner.Companion Companion",
            "public static String open",
            "private static String privateSet",
            "protected static String protectedSet",
            "public static String module",
            "public Owner()",
        ],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "private Companion()",
            "public final String getOpen()",
            "public final void setOpen(String)",
            "public final String getPrivateSet()",
            "public final String getProtectedSet()",
            "protected final void setProtectedSet(String)",
            "public final String getModule$main()",
            "public final void setModule$main(String)",
        ],
    );
}

#[test]
fn jvm_static_copies_a_member_to_the_class() {
    let view = View::of(
        r#"
package p
class Owner {
    companion object {
        @JvmStatic fun plain() {}
        @JvmStatic private fun own() {}
        @JvmStatic internal fun module() {}
        @JvmStatic fun <T> generic(t: T): T = t
        @JvmStatic fun List<Number>.extension(x: List<Number>) {}
        @JvmStatic @JvmName("renamed") fun named() {}
        @JvmStatic @Throws(java.io.IOException::class) fun throwing() {}
        fun instance() {}
    }
}
"#,
    );
    view.assert_members(
        "Owner",
        &[
            "public static final Owner.Companion Companion",
            "public Owner()",
            "public static final void plain()",
            "private static final void own()",
            "public static final void module$main()",
            "public static final <T> T generic(T)",
            "public static final void extension(java.util.List<? extends Number>, java.util.List<? extends Number>)",
            "public static final void renamed()",
            "public static final void throwing() throws java.io.IOException",
        ],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "private Companion()",
            "public final void plain()",
            "private final void own()",
            "public final void module$main()",
            "public final <T> T generic(T)",
            "public final void extension(java.util.List<? extends Number>, java.util.List<? extends Number>)",
            "public final void renamed()",
            "public final void throwing() throws java.io.IOException",
            "public final void instance()",
        ],
    );
}

#[test]
fn jvm_static_copies_every_overload() {
    let view = View::of(
        r#"
package p
class Owner {
    companion object {
        @JvmStatic @JvmOverloads fun both(a: Int = 1, b: String = "") {}
        @JvmOverloads fun instance(a: Int = 1) {}
        @JvmStatic fun single(a: Int = 1) {}
    }
}
"#,
    );
    view.assert_members(
        "Owner",
        &[
            "public static final Owner.Companion Companion",
            "public Owner()",
            "public static final void both(int, String)",
            "public static final void single(int)",
            "public static final void both(int)",
            "public static final void both()",
        ],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "private Companion()",
            "public final void both(int, String)",
            "public final void instance(int)",
            "public final void single(int)",
            "public final void both(int)",
            "public final void both()",
            "public final void instance()",
        ],
    );
}

#[test]
fn jvm_static_on_a_property_copies_the_accessors_it_targets() {
    let view = View::of(
        "
package p
class Owner {
    companion object {
        @JvmStatic val read: Int = 1
        @JvmStatic var both: Int = 1
        @get:JvmStatic var getterOnly: Int = 1
        @set:JvmStatic var setterOnly: Int = 1
        @JvmStatic var guarded: Int = 1
            private set
        @JvmStatic var moduleSet: Int = 1
            internal set
        @JvmStatic internal var module: Int = 1
        @JvmStatic val String.extension: Int get() = 1
        var neither: Int = 1
    }
}
",
    );
    view.assert_members(
        "Owner",
        &[
            "public static final Owner.Companion Companion",
            "private static final int read",
            "private static int both",
            "private static int getterOnly",
            "private static int setterOnly",
            "private static int guarded",
            "private static int moduleSet",
            "private static int module",
            "private static int neither",
            "public Owner()",
            "public static final int getRead()",
            "public static final int getBoth()",
            "public static final void setBoth(int)",
            "public static final int getGetterOnly()",
            "public static final void setSetterOnly(int)",
            "public static final int getGuarded()",
            "public static final int getModuleSet()",
            "public static final void setModuleSet$main(int)",
            "public static final int getModule$main()",
            "public static final void setModule$main(int)",
            "public static final int getExtension(String)",
        ],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "private Companion()",
            "public final int getRead()",
            "public final int getBoth()",
            "public final void setBoth(int)",
            "public final int getGetterOnly()",
            "public final void setGetterOnly(int)",
            "public final int getSetterOnly()",
            "public final void setSetterOnly(int)",
            "public final int getGuarded()",
            "public final int getModuleSet()",
            "public final void setModuleSet$main(int)",
            "public final int getModule$main()",
            "public final void setModule$main(int)",
            "public final int getExtension(String)",
            "public final int getNeither()",
            "public final void setNeither(int)",
        ],
    );
}

/// The other fields stay on the companion's own class, for an interface has
/// none that is private or can be written.
#[test]
fn an_interface_holds_only_public_constants_and_jvm_fields() {
    let view = View::of(
        r#"
package p
interface Owner {
    companion object {
        const val PUBLIC: Int = 1
        internal const val MODULE: Int = 1
        private const val PRIVATE: Int = 1
        val plain: Int = 1
        lateinit var late: String
        private val own: Int = 1
        val computed: Int get() = 1
    }
}
interface Fields {
    companion object {
        @JvmField val a: String = "a"
        @JvmField val b: List<Number> = TODO()
    }
}
"#,
    );
    view.assert_members(
        "Owner",
        &[
            "public static final Owner.Companion Companion",
            "public static final int PUBLIC",
            "public static final int MODULE",
        ],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "public static final int PUBLIC",
            "public static final int MODULE",
            "private static final int PRIVATE",
            "private static final int plain",
            "public static String late",
            "private static final int own",
            "private Companion()",
            "public final int getPlain()",
            "public final String getLate()",
            "public final void setLate(String)",
            "public final int getComputed()",
        ],
    );
    view.assert_members(
        "Fields",
        &[
            "public static final Fields.Companion Companion",
            "public static final String a",
            "public static final java.util.List<Number> b",
        ],
    );
    view.assert_members("Fields.Companion", &["private Companion()"]);
}

#[test]
fn an_interfaces_static_copies_arent_final() {
    let view = View::of(
        "
package p
interface Owner {
    companion object {
        @JvmStatic fun plain() {}
        @JvmStatic fun <T> generic(x: T) {}
        @JvmStatic @JvmOverloads fun overloaded(x: Int = 1) {}
        @JvmStatic val read: Int = 1
        @JvmStatic var both: Int = 1
    }
}
",
    );
    view.assert_members(
        "Owner",
        &[
            "public static final Owner.Companion Companion",
            "public static void plain()",
            "public static <T> void generic(T)",
            "public static void overloaded(int)",
            "public static int getRead()",
            "public static int getBoth()",
            "public static void setBoth(int)",
            "public static void overloaded()",
        ],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "private static final int read",
            "private static int both",
            "private Companion()",
            "public final void plain()",
            "public final <T> void generic(T)",
            "public final void overloaded(int)",
            "public final int getRead()",
            "public final int getBoth()",
            "public final void setBoth(int)",
            "public final void overloaded()",
        ],
    );
}

#[test]
fn an_annotation_class_is_an_interface_to_its_companion() {
    let view = View::of(
        "
package p
annotation class Marker(val x: Int) {
    companion object {
        const val A: Int = 1
        val b: Int = 1
        @JvmStatic fun f() {}
    }
}
",
    );
    view.assert_members(
        "Marker",
        &[
            "public static final Marker.Companion Companion",
            "public static final int A",
            "public abstract int x()",
            "public static void f()",
        ],
    );
    view.assert_members(
        "Marker.Companion",
        &[
            "public static final int A",
            "private static final int b",
            "private Companion()",
            "public final int getB()",
            "public final void f()",
        ],
    );
}

#[test]
fn an_interface_has_no_field_for_a_private_companion() {
    let view = View::of(
        "
package p
interface Owner {
    private companion object {
        const val A: Int = 1
        @JvmStatic fun f() {}
        val b: Int = 1
    }
}
interface Near { companion object Named { fun f() {} } }
",
    );
    view.assert_members(
        "Owner",
        &["public static final int A", "public static void f()"],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "public static final int A",
            "private static final int b",
            "private Companion()",
            "public final void f()",
            "public final int getB()",
        ],
    );
    view.assert_members("Near", &["public static final Near.Named Named"]);
    view.assert_members("Near.Named", &["private Named()", "public final void f()"]);
}

#[test]
fn a_synthetic_member_of_a_companion_is_on_neither_class() {
    let view = View::of(
        r#"
package p
class Owner {
    companion object {
        @JvmSynthetic @JvmStatic fun f() {}
        @JvmStatic @get:JvmSynthetic var written: Int = 1
        @JvmStatic @set:JvmSynthetic var read: Int = 1
        @JvmSynthetic @JvmField val field: Int = 1
        @JvmSynthetic val backing: Int = 1
        @Deprecated("", level = DeprecationLevel.HIDDEN) @JvmStatic fun old() {}
    }
}
"#,
    );
    view.assert_members(
        "Owner",
        &[
            "public static final Owner.Companion Companion",
            "private static int written",
            "private static int read",
            "public Owner()",
            "public static final void setWritten(int)",
            "public static final int getRead()",
        ],
    );
    view.assert_members(
        "Owner.Companion",
        &[
            "private Companion()",
            "public final void setWritten(int)",
            "public final int getRead()",
            "public final int getBacking()",
        ],
    );
}

#[test]
fn a_companion_in_a_nested_class_serves_that_class() {
    let view = View::of(
        "
package p
class Outer {
    class Middle {
        companion object { @JvmStatic fun f() {} ; const val A: Int = 1 }
        class Leaf { companion object { const val B: Int = 1 } }
    }
}
",
    );
    view.assert_members("Outer", &["public Outer()"]);
    view.assert_members(
        "Outer.Middle",
        &[
            "public static final Outer.Middle.Companion Companion",
            "public static final int A",
            "public Middle()",
            "public static final void f()",
        ],
    );
    view.assert_members(
        "Outer.Middle.Companion",
        &["private Companion()", "public final void f()"],
    );
    view.assert_members(
        "Outer.Middle.Leaf",
        &[
            "public static final Outer.Middle.Leaf.Companion Companion",
            "public static final int B",
            "public Leaf()",
        ],
    );
    view.assert_members("Outer.Middle.Leaf.Companion", &["private Companion()"]);
}
