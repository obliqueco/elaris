browser.runtime.sendMessage("what-do-you-see").then(seen => document.title += ` ${JSON.stringify(seen)}`);
