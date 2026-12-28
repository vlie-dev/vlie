// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

package example;

import org.apache.commons.lang3.StringUtils;

public class App {
    boolean empty = StringUtils.isEmpty("");
    int broken = "wrong";
    int caller() { return FunctionsKt.answer(); }
    android.os.Bundle bundle = new android.os.Bundle();
}
