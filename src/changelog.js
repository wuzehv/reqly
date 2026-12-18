export function changelogSections(markdown) {
  return markdown.replace(/\r\n/g, "\n").split(/^##[ \t]+/m).slice(1).map(section => {
    const [title, ...lines] = section.split("\n");
    return { title: title.trim(), notes: lines.join("\n").trim() };
  });
}
