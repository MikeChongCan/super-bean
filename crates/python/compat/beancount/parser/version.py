from datetime import UTC, datetime


def compute_version_string(version, changeset, timestamp):
    parts = []
    if changeset:
        parts.append(
            changeset[:12]
            if changeset.startswith("git:")
            else changeset[:15]
            if changeset.startswith("hg:")
            else changeset
        )
    if timestamp:
        parts.append(str(datetime.fromtimestamp(timestamp, UTC).date()))
    return "Beancount " + version + (" (" + "; ".join(parts) + ")" if parts else "")


VERSION = compute_version_string("3.2.3", None, None)
