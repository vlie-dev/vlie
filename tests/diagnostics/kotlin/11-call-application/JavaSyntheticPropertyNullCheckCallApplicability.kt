//! verdict: kotlinc 2.4.20 reject h=dac4d5cda886e8bb ARGUMENT_TYPE_MISMATCH@26:21
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0
// ===== file: org/jetbrains/annotations/Nullable.java =====
package org.jetbrains.annotations;
import java.lang.annotation.*;
@Target({ElementType.METHOD, ElementType.PARAMETER, ElementType.FIELD, ElementType.TYPE_USE})
public @interface Nullable {}
// ===== file: view/BaseView.java =====
package view;
import org.jetbrains.annotations.Nullable;
public class BaseView {
    public void layout(int l, int t, int r, int b) {}
    public final Object getLayout() { return null; }
    @Nullable
    public final Object getNullableLayout() { return null; }
}
// ===== file: view/CustomView.kt =====
package view
class CustomView : BaseView() {
    fun draw() {
        if (layout != null) {
            consume(layout)
        }
        if (nullableLayout != null) {
            consume(nullableLayout) //~ K11003
        }
    }
    private fun consume(x: Any) {}
}
