// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The fixtures of the registered providers.

use std::any::type_name;

use super::{Fixture, Trigger};
use vlie_ide_edit::add_override::AddOverride;
use vlie_ide_edit::imports::expand::{ExpandOnDemandImport, ExpandStaticImport};
use vlie_ide_edit::replace_text::ReplaceText;

const fn quick(
    provider: fn() -> &'static str,
    name: &'static str,
    source: &'static str,
) -> Fixture {
    Fixture {
        provider,
        name,
        source,
        trigger: Trigger::Diagnostics,
    }
}

const fn file(provider: fn() -> &'static str, name: &'static str, source: &'static str) -> Fixture {
    Fixture {
        provider,
        name,
        source,
        trigger: Trigger::File,
    }
}

const ADD_IMPORT: fn() -> &'static str = super::add_import_name;
const REMOVE_IMPORT: fn() -> &'static str = || "vlie_ide_code_actions::code_actions::builtin::RemoveImport";
const ORGANIZE: fn() -> &'static str = || "vlie_ide_code_actions::code_actions::OrganizeImports";
const FIX_ALL: fn() -> &'static str = || "vlie_ide_code_actions::code_actions::FixAll";
const ADD_OVERRIDE: fn() -> &'static str = type_name::<AddOverride>;
const REPLACE_TEXT: fn() -> &'static str = type_name::<ReplaceText>;

pub(super) const FIXTURES: &[Fixture] = &[
    Fixture {
        provider: type_name::<vlie_ide_change_signature::refactor_signature::ChangeSignature>,
        name: "Service.java",
        source: "// ===== file: p/Service.java =====
package p;
public class Service {
    public long compute(int value) { return value + 1; }
    long own() { return compute(10); }
}
// ===== file: p/Tag.java =====
package p;
public class Tag {
    public static Tag empty() { return new Tag(); }
}
// ===== file: q/FastService.java =====
package q;
import p.Service;
public class FastService extends Service {
    @Override
    public long compute(int value) { return value * 2; }
}
// ===== file: use.kt =====
package q
import p.Service
fun run(s: Service): Long = s.compute(5)
",
        trigger: Trigger::CursorWithOptions(
            "compute(int value)",
            &[("parameters", "#0 long count, p.Tag tag = p.Tag.empty()")],
        ),
    },
    Fixture {
        provider: type_name::<vlie_ide_parameter_edits::change_signature::RemoveParameter>,
        name: "Box.java",
        source: "// ===== file: p/Box.java =====
package p;
public class Box {
    public static int size(int first, int middle, long last) { return first; }
    int own() { return size(1, 2, 3L); }
}
// ===== file: use.kt =====
package q
import p.Box
fun next(): Int = 1
fun use(): Int {
    val size = Box.size(1, next(), 3L)
    return size + Box.size(4, 5, 6L)
}
",
        trigger: Trigger::Cursor("int middle"),
    },
    Fixture {
        provider: type_name::<vlie_ide_parameter_edits::change_signature::RemoveParameter>,
        name: "lib.kt",
        source: "// ===== file: p/lib.kt =====
package p
fun size(first: Int, middle: Int, last: String): Int = first + last.length
fun own(): Int = size(1, 2, \"a\") + size(last = \"b\", middle = 2, first = 1)
// ===== file: User.java =====
package q;
class User {
    int next() { return 1; }
    int use() { return p.LibKt.size(1, next(), \"a\"); }
}
",
        trigger: Trigger::Cursor("middle: "),
    },
    Fixture {
        provider: type_name::<vlie_ide_parameter_edits::change_signature::RemoveParameter>,
        name: "Box.kts",
        source: "class Box { fun size(middle: Int, last: String): Int = last.length }
val size = Box().size(2, \"a\")
",
        trigger: Trigger::Cursor("middle: "),
    },
    Fixture {
        provider: type_name::<vlie_ide_parameter_edits::change_signature::MoveParameter>,
        name: "Box.java",
        source: "// ===== file: p/Box.java =====
package p;
public class Box {
    public static int size(int first, int middle, long last) { return first; }
    int own() { return size(1, 2, 3L); }
}
// ===== file: use.kt =====
package q
import p.Box
fun next(): Int = 1
fun use(): Int {
    val size = Box.size(1, next(), 3L)
    return size + Box.size(4, 5, 6L)
}
",
        trigger: Trigger::Cursor("int middle"),
    },
    Fixture {
        provider: type_name::<vlie_ide_parameter_edits::change_signature::MoveParameter>,
        name: "lib.kt",
        source: "// ===== file: p/lib.kt =====
package p
fun size(first: Int, middle: Int, last: String): Int = first + last.length
fun own(): Int = size(1, 2, \"a\") + size(last = \"b\", middle = 2, first = 1)
// ===== file: User.java =====
package q;
class User {
    int next() { return 1; }
    int use() { return p.LibKt.size(1, next(), \"a\"); }
}
",
        trigger: Trigger::Cursor("middle: "),
    },
    Fixture {
        provider: type_name::<vlie_ide_parameter_edits::change_signature::MoveParameter>,
        name: "Box.kts",
        source: "class Box { fun size(middle: Int, last: String): Int = last.length }
val size = Box().size(2, \"a\")
",
        trigger: Trigger::Cursor("middle: "),
    },
    Fixture {
        provider: type_name::<vlie_ide_extract_local::refactor::ExtractLocal>,
        name: "Extract.java",
        source: "class Extract { int f() { int x = 12; return 12 + 30; } }",
        trigger: Trigger::Cursor("12;"),
    },
    Fixture {
        provider: type_name::<vlie_ide_extract_local::refactor::ExtractLocal>,
        name: "Extract.kt",
        source: "fun f(): Int { return 12 + 30 }",
        trigger: Trigger::Cursor("12 + 30"),
    },
    Fixture {
        provider: type_name::<vlie_ide_extract_local::refactor::ExtractLocal>,
        name: "Extract.kts",
        source: "fun f(): Int { return 12 + 30 }",
        trigger: Trigger::Cursor("12 + 30"),
    },
    quick(
        ADD_IMPORT,
        "User.java",
        "// ===== file: q/User.java =====
package q;
class User { Helper make() { return new Helper(); } int size() { return Tools.size(); } }
// ===== file: p/Helper.java =====
package p;
public class Helper {}
// ===== file: p/Tools.java =====
package p;
public class Tools { public static int size() { return 0; } }
",
    ),
    // An import that names no type keeps its simple name, so the use is
    // qualified instead.
    quick(
        ADD_IMPORT,
        "User.java",
        "// ===== file: q/User.java =====
package q;
import missing.Helper;
class User { Helper helper; }
// ===== file: p/Helper.java =====
package p;
public class Helper {}
",
    ),
    quick(
        ADD_IMPORT,
        "User.kt",
        "// ===== file: q/User.kt =====
package q

import missing.Helper

class User(val helper: Helper)
// ===== file: p/Helper.kt =====
package p

class Helper
",
    ),
    quick(
        ADD_IMPORT,
        "User.kt",
        "// ===== file: q/User.kt =====
package q

class User(val helper: Helper) {
    fun make() = Helper()
}
// ===== file: p/Helper.kt =====
package p

class Helper
",
    ),
    quick(
        ADD_IMPORT,
        "Callables.kt",
        "// ===== file: q/Callables.kt =====
package q

class User(val count: myAlias) {
    fun run(text: String) {
        helper()
        val x = flag
        text.shout()
    }
}
// ===== file: p/Api.kt =====
package p

typealias myAlias = Int
fun helper() {}
val flag: Boolean = true
fun String.shout(): String = this
",
    ),
    quick(
        ADD_IMPORT,
        "User.kts",
        "// ===== file: q/User.kts =====
val helper: Helper? = null
// ===== file: p/Helper.kt =====
package p

class Helper
",
    ),
    quick(
        REMOVE_IMPORT,
        "User.java",
        "package q;
import java.util.List;
import java.util.Map;
import java.util.Set;

class User { Set<String> names; }
",
    ),
    quick(
        REMOVE_IMPORT,
        "User.kt",
        "// ===== file: q/User.kt =====
package q

import p.First
import p.Second
import p.first as unused

class User(val second: Second)
// ===== file: p/Types.kt =====
package p

class First
class Second

fun first() {}
",
    ),
    quick(
        REMOVE_IMPORT,
        "User.kts",
        "// ===== file: q/User.kts =====
import p.First
import p.Second

val second: Second? = null
// ===== file: p/Types.kt =====
package p

class First
class Second
",
    ),
    file(
        ORGANIZE,
        "User.java",
        "package q;
import java.util.Set;
import java.util.List;
import java.util.Map;

class User { Set<String> names; List<String> order; }
",
    ),
    file(
        ORGANIZE,
        "User.kt",
        "// ===== file: q/User.kt =====
package q

import p.Second
import p.First
import p.First

class User(val first: First, val second: Second)
// ===== file: p/Types.kt =====
package p

class First
class Second
",
    ),
    file(
        ORGANIZE,
        "User.kts",
        "// ===== file: q/User.kts =====
import p.Second
import p.First

val pair: Pair<First, Second>? = null
// ===== file: p/Types.kt =====
package p

class First
class Second
",
    ),
    file(
        FIX_ALL,
        "User.java",
        "// ===== file: q/User.java =====
package q;
import java.util.List;

class User { Helper first; Other second; }
// ===== file: p/Helper.java =====
package p;
public class Helper {}
// ===== file: p/Other.java =====
package p;
public class Other {}
",
    ),
    file(
        FIX_ALL,
        "User.kt",
        "// ===== file: q/User.kt =====
package q

class User(val helper: Helper, val other: Other)
// ===== file: p/Types.kt =====
package p

class Helper
class Other
",
    ),
    file(
        FIX_ALL,
        "User.kts",
        "// ===== file: q/User.kts =====
val helper: Helper? = null
val other: Other? = null
// ===== file: p/Types.kt =====
package p

class Helper
class Other
",
    ),
    Fixture {
        provider: type_name::<ExpandOnDemandImport>,
        name: "Main.java",
        source: "package m;
import p.*;
class Main { Helper helper; }
// ===== file: p/Helper.java =====
package p;
public class Helper {}
",
        trigger: Trigger::Cursor("p.*"),
    },
    Fixture {
        provider: type_name::<ExpandStaticImport>,
        name: "Main.java",
        source: "package m;
import static p.Helper.twice;
class Main { int f() { return twice(2); } }
// ===== file: p/Helper.java =====
package p;
public class Helper { public static int twice(int n) { return n * 2; } }
",
        trigger: Trigger::Cursor("p.Helper"),
    },
    Fixture {
        provider: ADD_OVERRIDE,
        name: "Child.java",
        source: "class Parent { void run() {} }
class Child extends Parent {
    /** Runs. */
    void run() {}
}
",
        trigger: Trigger::Cursor("run() {}\n}"),
    },
    Fixture {
        provider: ADD_OVERRIDE,
        name: "Child.java",
        source: "interface Task { void run(); }
class Override {}
class Child implements Task {
    public void run() {}
}
",
        trigger: Trigger::Cursor("public void"),
    },
    quick(
        REPLACE_TEXT,
        "Parse.java",
        "//! enable: J54001
class Parse {
    int f(String s) { return Integer.valueOf(s).intValue(); }
    boolean g(String s) { return Boolean.valueOf(s).booleanValue(); }
}
",
    ),
    quick(
        REPLACE_TEXT,
        "Text.java",
        "//! enable: J54002
class Text {
    String f(int i) { return Integer.valueOf(i).toString(); }
    int g(int a, int b) { return Integer.valueOf(a).compareTo(b); }
}
",
    ),
    quick(
        REPLACE_TEXT,
        "Hash.java",
        "//! enable: J54003
class Hash {
    int f(long v) { return(int) (v ^ (v >>> 32)); }
}
",
    ),
    quick(
        REPLACE_TEXT,
        "HashOfHash.java",
        "//! enable: J54004
import java.util.Objects;

class HashOfHash {
    String name;
    int field() { return Objects.hash(name.hashCode()); }
}
",
    ),
    quick(
        REPLACE_TEXT,
        "Dates.java",
        "//! enable: J54005
import java.util.Date;

class Dates {
    boolean f(Date a, Date b) { return a.before(b) || a.equals(b); }
}
",
    ),
    quick(
        REPLACE_TEXT,
        "Combine.java",
        "//! enable: J54006
class Combine {
    String name;
    String other;
    @Override
    public int hashCode() {
        int result = name != null ? name.hashCode() : 0;
        result = 31 * result + (other != null ? other.hashCode() : 0);
        return result;
    }
}
",
    ),
];
