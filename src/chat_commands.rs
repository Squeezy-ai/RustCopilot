//! Парсер игровых команд из чата (порт `core.py::_handle_chat_command`).
//!
//! Команда начинается с префикса (по умолчанию `!`), регистр не важен.

/// Распознанная команда чата.
#[derive(Debug, Clone, PartialEq)]
pub enum ChatCommand {
    /// Игровое время (алиасы: `time`, `время`).
    Time,
    /// Состав команды (алиасы: `team`, `тим`, `команда`).
    Team,
    /// Онлайновая population сервера (алиасы: `pop`, `онлайн`).
    Pop,
    /// Справка по командам (алиасы: `help`, `помощь`).
    Help,
    /// Таймер на N секунд (алиасы: `timer`, `таймер` + длительность).
    Timer { seconds: f64 },
}

/// Парсит длительность в секунды: `"5m"`, `"90s"`, `"2h"`, `"1h30m"`,
/// `"1h 20m"`, `"45"` (голое число = минуты). Поддерживает и русские единицы
/// (`с`, `м`, `ч`). Возвращает `None` для пустого или полностью нечислового
/// ввода, а также для нулевой суммы.
pub fn parse_duration(s: &str) -> Option<f64> {
    let text = s.trim().to_lowercase();
    let chars: Vec<char> = text.chars().collect();
    let mut total = 0.0f64;
    let mut any = false;
    let mut i = 0usize;

    while i < chars.len() {
        // Число: цифры с необязательной одной точкой.
        let start = i;
        let mut dot_seen = false;
        while i < chars.len() && (chars[i].is_ascii_digit() || (chars[i] == '.' && !dot_seen)) {
            if chars[i] == '.' {
                dot_seen = true;
            }
            i += 1;
        }
        if i == start {
            // Не число — пропускаем символ (число без значения игнорируется).
            i += 1;
            continue;
        }
        let number: f64 = chars[start..i].iter().collect::<String>().parse().ok()?;
        // Необязательный пробел, затем необязательная единица.
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        let unit = chars.get(i).copied().unwrap_or('\0');
        let multiplier = match unit {
            's' | 'с' => {
                i += 1;
                1.0
            }
            'm' | 'м' => {
                i += 1;
                60.0
            }
            'h' | 'ч' => {
                i += 1;
                3600.0
            }
            // Голое число = минуты.
            _ => 60.0,
        };
        total += number * multiplier;
        any = true;
    }

    if any && total > 0.0 {
        Some(total)
    } else {
        None
    }
}

/// Разбирает текст чата в [`ChatCommand`].
///
/// Текст должен начинаться с `prefix`; имя команды сравнивается без учёта
/// регистра. `Timer` требует корректной длительности (см. [`parse_duration`]),
/// иначе возвращается `None`.
pub fn parse(text: &str, prefix: char) -> Option<ChatCommand> {
    let rest = text.strip_prefix(prefix)?;
    let (cmd, arg) = match rest.find(' ') {
        Some(pos) => (&rest[..pos], rest[pos + 1..].trim()),
        None => (rest, ""),
    };
    match cmd.trim().to_lowercase().as_str() {
        "time" | "время" => Some(ChatCommand::Time),
        "team" | "тим" | "команда" => Some(ChatCommand::Team),
        "pop" | "онлайн" => Some(ChatCommand::Pop),
        "help" | "помощь" => Some(ChatCommand::Help),
        "timer" | "таймер" => Some(ChatCommand::Timer {
            seconds: parse_duration(arg)?,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_commands_and_aliases() {
        assert_eq!(parse("!time", '!'), Some(ChatCommand::Time));
        assert_eq!(parse("!ВРЕМЯ", '!'), Some(ChatCommand::Time));
        assert_eq!(parse("!team", '!'), Some(ChatCommand::Team));
        assert_eq!(parse("!Тим", '!'), Some(ChatCommand::Team));
        assert_eq!(parse("!команда", '!'), Some(ChatCommand::Team));
        assert_eq!(parse("!pop", '!'), Some(ChatCommand::Pop));
        assert_eq!(parse("!ОНЛАЙН", '!'), Some(ChatCommand::Pop));
        assert_eq!(parse("!help", '!'), Some(ChatCommand::Help));
        assert_eq!(parse("!помощь", '!'), Some(ChatCommand::Help));
    }

    #[test]
    fn parses_timer_with_argument() {
        assert_eq!(
            parse("!timer 5m", '!'),
            Some(ChatCommand::Timer { seconds: 300.0 })
        );
        assert_eq!(
            parse("!таймер 1h30m", '!'),
            Some(ChatCommand::Timer { seconds: 5400.0 })
        );
    }

    #[test]
    fn rejects_invalid_input() {
        // Нет префикса.
        assert_eq!(parse("time", '!'), None);
        assert_eq!(parse("", '!'), None);
        // Неизвестная команда.
        assert_eq!(parse("!foo", '!'), None);
        // Таймер без аргумента или с мусором.
        assert_eq!(parse("!timer", '!'), None);
        assert_eq!(parse("!timer abc", '!'), None);
        // Только префикс.
        assert_eq!(parse("!", '!'), None);
    }

    #[test]
    fn custom_prefix() {
        assert_eq!(parse("#время", '#'), Some(ChatCommand::Time));
        assert_eq!(parse("!время", '#'), None);
    }

    #[test]
    fn duration_formats() {
        assert_eq!(parse_duration("5m"), Some(300.0));
        assert_eq!(parse_duration("90s"), Some(90.0));
        assert_eq!(parse_duration("2h"), Some(7200.0));
        assert_eq!(parse_duration("1h30m"), Some(5400.0));
        assert_eq!(parse_duration("1h 20m"), Some(4800.0));
        // Голое число = минуты.
        assert_eq!(parse_duration("45"), Some(2700.0));
        // Дробные числа и русские единицы.
        assert_eq!(parse_duration("1.5m"), Some(90.0));
        assert_eq!(parse_duration("2ч"), Some(7200.0));
        assert_eq!(parse_duration(" 10М "), Some(600.0));
    }

    #[test]
    fn duration_invalid_returns_none() {
        assert_eq!(parse_duration(""), None);
        assert_eq!(parse_duration("   "), None);
        assert_eq!(parse_duration("abc"), None);
        assert_eq!(parse_duration("0m"), None);
        // Trailing junk after a number is ignored (unit is optional), like in
        // the Python original: "5x" reads as bare 5 -> minutes.
        assert_eq!(parse_duration("5x"), Some(300.0));
    }
}
