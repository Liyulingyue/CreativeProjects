#!/usr/bin/env bash
# 把 references/<书名>/src 下的分章文本合成 MP3。
# 已经存在的章节会跳过，中断后重跑即可续上。
set -u

cd "$(dirname "$0")"
PY=.venv/bin/python
LOG=output/build2.log

# 书名|原始文件|章节目录|书名（念出来用）
BOOKS=(
  "happy-prince|pg902|references/happy-prince/src|The Happy Prince and Other Tales, by Oscar Wilde."
  "just-so-stories|pg2781|references/just-so-stories/src|Just So Stories, by Rudyard Kipling."
  "aesop|pg11339|references/aesop/src|Aesop's Fables, a new translation by G. K. Chesterton."
  "chinese-fairy-book|pg29939|references/chinese-fairy-book/src|The Chinese Fairy Book, by Arthur David Waley."
  "chinese-folk-lore-tales|pg26070|references/chinese-folk-lore-tales/src|Chinese Folk-Lore Tales, by J. F. Black."
  "wizard-of-oz|pg55|references/wizard-of-oz/src|The Wonderful Wizard of Oz, by L. Frank Baum."
  "peter-rabbit|pg14838|references/peter-rabbit/src|The Tale of Peter Rabbit, by Beatrix Potter."
  "tangled-tale|pg29042|references/tangled-tale/src|A Tangled Tale, by Lewis Carroll."
  "amusements-in-mathematics|pg16713|references/amusements-in-mathematics/src|Amusements in Mathematics, by Henry Ernest Dudeney."
  "pictorial-composition|pg26638|references/pictorial-composition/src|Pictorial Composition, by Henry Rankin Poore."
  "brightest-africa|pg64675|references/brightest-africa/src|In Brightest Africa, by Carl Akeley."
  "wildest-africa-1|pg54922|references/wildest-africa-1/src|In Wildest Africa, Volume One, by C. G. Schillings."
  "wildest-africa-2|pg54923|references/wildest-africa-2/src|In Wildest Africa, Volume Two, by C. G. Schillings."
  "zoopraxography|pg40215|references/zoopraxography/src|Descriptive Zoopraxography, by Eadweard Muybridge."
  "naturalistic-photography|pg56833|references/naturalistic-photography/src|Naturalistic Photography for Students of the Art, by Henry Peach Robinson."
  "naturalistic-photography-appendix|pg56833|references/naturalistic-photography-appendix/src|Naturalistic Photography for Students of the Art, by Henry Peach Robinson."
)

for entry in "${BOOKS[@]}"; do
  IFS='|' read -r name pg src title <<< "$entry"
  echo "=== $name ===" | tee -a "$LOG"
  $PY -I -u build_gutenberg.py tts "$src" "output/$name/audio" \
      --name "$name" --book-title "$title" 2>&1 | tee -a "$LOG"
  echo "=== $name 结束，退出码 ${PIPESTATUS[0]} ===" | tee -a "$LOG"
done

echo "全部完成" | tee -a "$LOG"
