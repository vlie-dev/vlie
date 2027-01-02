//! xlint: exports
//! verdict: javac 27.0.1.1 accept h=84df8803017d828c compiler.warn.leaks.not.accessible(-,kindname.class)@65:14 compiler.warn.leaks.not.accessible.unexported(-,kindname.class)@67:28 compiler.warn.leaks.not.accessible.unexported.qualified(-,kindname.class)@69:18 compiler.warn.leaks.not.accessible.not.required.transitive(-,kindname.class)@71:19
// ===== file: n/module-info.java =====
module n { exports o; }
// ===== file: n/o/Doc.java =====
package o;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target(ElementType.TYPE_USE)
public @interface Doc {}
// ===== file: m/module-info.java =====
module m {
    requires n;
    exports p;
    exports s to n;
}
// ===== file: m/q/Doc.java =====
package q;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target(ElementType.TYPE_USE)
public @interface Doc {}
// ===== file: m/s/Doc.java =====
package s;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target(ElementType.TYPE_USE)
public @interface Doc {}
// ===== file: m/q/Plain.java =====
package q;

import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Target({ElementType.TYPE_USE, ElementType.TYPE_PARAMETER})
public @interface Plain {}
// ===== file: m/p/Own.java =====
package p;

import java.lang.annotation.Documented;
import java.lang.annotation.ElementType;
import java.lang.annotation.Target;

@Documented
@Target(ElementType.TYPE_PARAMETER)
@interface Own {}
// ===== file: m/p/C.java =====
package p;

import java.util.List;

public class C {
    public <@Own T> void typeParameter() {}
    //~^ J25020 documented-annotation-inside-a-type
    public void receiver(@q.Doc C this) {}
    //~^ J25021 documented-annotation-inside-a-type
    public int @s.Doc [] dimension;
    //~^ J25022 documented-annotation-inside-a-type
    public List<@o.Doc ?> wildcard;
    //~^ J25023 documented-annotation-inside-a-type
    public <@q.Plain T> void undocumented(@q.Plain C this, int @q.Plain [] x) {}
}
