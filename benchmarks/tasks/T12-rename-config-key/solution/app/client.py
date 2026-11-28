from app import config


class Client:
    def __init__(self, config_text):
        cfg = config.load(config_text)
        self.host = cfg["host"]
        self.timeout = cfg["timeout_s"]
