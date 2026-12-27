# Only package names, Unix seconds and the partial flag are stored.
function take(token) {
    sub(/^[[:space:]]+/, "", json)
    if (substr(json,1,length(token)) != token) return 0
    json=substr(json,length(token)+1)
    return 1
}
function name(    value) {
    if (!take("\"") || !match(json,/^[a-zA-Z0-9][a-zA-Z0-9+._:-]*"/) || RLENGTH>201) return ""
    value=substr(json,1,RLENGTH-1)
    json=substr(json,RLENGTH+1)
    return value
}
function parse(    key,p,t) {
    if (!take("{")) return 0
    do {
        key=name()
        if (key in seen || !take(":")) return 0
        seen[key]=1
        if (key=="installed") {
            if (!take("{")) return 0
            if (take("}")) continue
            do {
                p=name()
                if (!p || !take(":")) return 0
                sub(/^[[:space:]]+/,"",json)
                if (!match(json,/^(0|[1-9][0-9]*)/)) return 0
                t=substr(json,1,RLENGTH)
                if (length(t)>20 || (length(t)==20 && "n" t > "n18446744073709551615")) return 0
                installed[p]=t
                json=substr(json,RLENGTH+1)
            } while (take(","))
            if (!take("}")) return 0
        } else if (key=="prepared") {
            if (!take("[")) return 0
            if (take("]")) continue
            do {
                p=name()
                if (!p) return 0
                prepared[p]=1
            } while (take(","))
            if (!take("]")) return 0
        } else if (key=="partial") {
            if (take("true")) partial="true"
            else if (!take("false")) return 0
        } else return 0
    } while (take(","))
    return seen["installed"] && take("}") && json ~ /^[[:space:]]*$/
}
{ json=json $0 "\n" }
END {
    partial="false"
    if (!parse()) {
        for (p in installed) delete installed[p]
        for (p in prepared) delete prepared[p]
        partial="true"
    }
    if (add!="" && !(add in installed)) installed[add]=stamp
    n=split(gone,items," ")
    for (i=1;i<=n;i++) {
        if (items[i] in prepared) exit 93
        delete installed[items[i]]
    }
    n=split(prepare,items," ")
    for (i=1;i<=n;i++) prepared[items[i]]=1
    printf "{\"installed\":{"
    sep=""
    for (p in installed) {
        printf "%s\"%s\":%s", sep,p,installed[p]
        sep=","
    }
    printf "},\"prepared\":["
    sep=""
    for (p in prepared) {
        printf "%s\"%s\"",sep,p
        sep=","
    }
    printf "],\"partial\":%s}\n",partial
}
