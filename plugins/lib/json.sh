# Shared helper of the scripts that print JSON. A script loads it after
# validate.sh.

# Print a value as a JSON string, its quotes included: a quote, a backslash
# and each control character are escaped, so no value can change the
# document around it.
# Usage: json_text "$VALUE"
json_text() {
    printf '%s' "$1" | awk '
        BEGIN {
            for (i = 1; i < 32; i++) code[sprintf("%c", i)] = sprintf("\\u%04x", i)
            printf "\""
        }
        {
            if (NR > 1) printf "\\n"
            n = length($0)
            for (i = 1; i <= n; i++) {
                c = substr($0, i, 1)
                if (c == "\\") printf "\\\\"
                else if (c == "\"") printf "\\\""
                else if (c in code) printf "%s", code[c]
                else printf "%s", c
            }
        }
        END { printf "\"" }'
}
