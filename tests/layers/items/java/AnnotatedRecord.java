// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

record AnnotatedRecord(@Nullable String nickname, @javax.annotation.Nonnull String... aliases) {}

class AnnotatedFields {
    @javax.annotation.Nullable String single, array[];
}
