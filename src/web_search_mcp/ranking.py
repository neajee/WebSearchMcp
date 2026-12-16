import math
import re
import unicodedata
from collections import Counter
from datetime import datetime, timezone
from email.utils import parsedate_to_datetime

TOKEN_PATTERN = re.compile(r"[\u3400-\u9fff]+|(?:(?![\u3400-\u9fff])[^\W_])+", re.UNICODE)
RECENCY_INTENT_PATTERN = re.compile(
    r"最新|今天|今日|最近|刚刚|实时|目前|现在|当前|这两天|本周|本月|"
    r"latest|today|recent|recently|breaking|current|now|news",
    re.IGNORECASE,
)
BM25_K1 = 1.5
BM25_B = 0.75
TITLE_WEIGHT = 2.5
RECENCY_BOOST_MAX = 2.0
RECENCY_DECAY_DAYS = 30.0


def _strip_accents(value: str) -> str:
    decomposed = unicodedata.normalize("NFKD", value)
    return "".join(char for char in decomposed if not unicodedata.combining(char))


def normalize_text(text: str) -> str:
    """NFKC + accent folding + case folding for consistent query/result tokens."""
    return _strip_accents(unicodedata.normalize("NFKC", str(text))).casefold()


def _tokens(text: str) -> list[str]:
    tokens: list[str] = []
    for chunk in TOKEN_PATTERN.findall(normalize_text(text)):
        if "\u3400" <= chunk[0] <= "\u9fff":
            tokens.extend([chunk] if len(chunk) == 1 else [chunk[i:i + 2] for i in range(len(chunk) - 1)])
        else:
            tokens.append(chunk)
    return tokens


def prefers_recent(query: str, time_range: str | None = None) -> bool:
    return bool(time_range) or bool(RECENCY_INTENT_PATTERN.search(query or ""))


def _parse_published(value) -> datetime | None:
    if value is None or value == "":
        return None
    if isinstance(value, (int, float)):
        timestamp = float(value)
        if timestamp > 10_000_000_000:
            timestamp /= 1000
        try:
            return datetime.fromtimestamp(timestamp, tz=timezone.utc)
        except (OverflowError, OSError, ValueError):
            return None
    text = str(value).strip()
    if not text:
        return None
    try:
        parsed = datetime.fromisoformat(text.replace("Z", "+00:00"))
        return parsed if parsed.tzinfo else parsed.replace(tzinfo=timezone.utc)
    except ValueError:
        try:
            parsed = parsedate_to_datetime(text)
            return parsed if parsed.tzinfo else parsed.replace(tzinfo=timezone.utc)
        except (TypeError, ValueError, IndexError):
            return None


def _recency_boost(published_date, now: datetime) -> float:
    published = _parse_published(published_date)
    if published is None:
        return 0.0
    age_days = max(0.0, (now - published.astimezone(timezone.utc)).total_seconds() / 86400)
    if age_days > RECENCY_DECAY_DAYS * 12:
        return 0.0
    return round(RECENCY_BOOST_MAX * math.exp(-age_days / RECENCY_DECAY_DAYS), 4)


def rank_results(
    query: str,
    results: list[dict],
    prefer_recent: bool | None = None,
    now: datetime | None = None,
) -> list[dict]:
    """Rank results with BM25 over title/snippet plus an optional recency boost."""
    if not results:
        return results
    query_terms = list(dict.fromkeys(_tokens(query)))
    if not query_terms:
        return results
    use_recency = prefers_recent(query) if prefer_recent is None else prefer_recent
    current = now or datetime.now(timezone.utc)

    documents = []
    for result in results:
        title = _tokens(str(result.get("title", "")))
        snippet = _tokens(str(result.get("snippet", "")))
        documents.append((title, snippet, Counter(title), Counter(snippet)))

    doc_frequency = Counter()
    lengths = []
    for title, snippet, *_ in documents:
        doc_frequency.update(set(title + snippet))
        lengths.append(len(title) * TITLE_WEIGHT + len(snippet))
    average_length = sum(lengths) / max(len(lengths), 1) or 1

    ranked = []
    for index, (result, document) in enumerate(zip(results, documents)):
        title, snippet, title_tf, snippet_tf = document
        length = lengths[index]
        score = 0.0
        for term in query_terms:
            frequency = title_tf[term] * TITLE_WEIGHT + snippet_tf[term]
            if not frequency:
                continue
            idf = math.log(1 + (len(results) - doc_frequency[term] + 0.5) / (doc_frequency[term] + 0.5))
            denominator = frequency + BM25_K1 * (1 - BM25_B + BM25_B * length / average_length)
            score += idf * frequency * (BM25_K1 + 1) / denominator
        title_text = " ".join(title)
        content_text = " ".join(title + snippet)
        query_text = " ".join(query_terms)
        if query_text and query_text in title_text:
            score += 1.5
        elif query_text and query_text in content_text:
            score += 0.5
        if use_recency:
            boost = _recency_boost(result.get("published_date"), current)
            score += boost
            scored = {**result, "recency_boost": boost}
        else:
            scored = result
        ranked.append(({**scored, "relevance_score": round(score, 4)}, score, index))

    def source_score(result: dict) -> float:
        score = result.get("score")
        return float(score) if isinstance(score, (int, float)) else 0.0

    ranked.sort(key=lambda item: (item[1], source_score(item[0]), -item[2]), reverse=True)
    return [item[0] for item in ranked]
