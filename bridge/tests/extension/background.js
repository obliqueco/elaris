const startup = Promise.all([
    browser.tabs.query({ discarded: false }),
    browser.windows.getAll({ populate: true }),
]);
browser.action.setBadgeText({ text: "wait" });
startup.then(([tabs, windows]) => {
    const complete = tabs.length === 2 && windows.length === 2 && windows.every(window =>
        window.tabs.length === 1 && tabs.some(tab => tab.id === window.tabs[0].id && tab.windowId === window.id));
    return browser.action.setBadgeText({ text: complete ? "both" : "miss" });
}, () => browser.action.setBadgeText({ text: "fail" }));

const url = "https://elaris.test/";
const whatISee = async () => {
    const { runs = 0 } = await browser.storage.local.get("runs");
    await browser.storage.local.set({ runs: runs + 1 });
    const cookies = await browser.cookies.getAll({ url });
    await browser.cookies.set({ url, name: "seen", value: "yes", expirationDate: Date.now() / 1000 + 3600 });
    const tabs = await browser.tabs.query({});
    return {
        runs: runs + 1,
        cookies: cookies.length,
        origin: browser.runtime.getURL(""),
        tabs: tabs.map(tab => tab.url).join(" "),
    };
};
browser.runtime.onMessage.addListener((message, sender) => {
    if (message === "what-do-you-see") return whatISee();
    if (message === "choose-login" && sender.tab && sender.frameId > 0) {
        return browser.tabs.sendMessage(sender.tab.id, {
            username: "example",
            password: "fixture"
        }, { frameId: 0 });
    }
});
